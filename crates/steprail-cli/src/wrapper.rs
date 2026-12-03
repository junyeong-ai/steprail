//! What a wrapper does before it becomes its agent CLI, whichever agent CLI that is: find the run's
//! issue and repository, check the repository out through the daemon, read the repository contract
//! at the base commit and run its setup commands. A run the wrapper cannot prepare as the contract
//! says is refused on its issue rather than started with less than the contract asks.

pub(crate) mod claude;
pub(crate) mod codex;

use std::io;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

use steprail_contract::Writable;
use steprail_multica::{IssueId, Multica, MulticaError, ProjectResource, Repository, RunIssue};

use crate::base_commit::{Base, BaseError};
use crate::git::{Git, GitError};
use crate::issue_branch::{self, BranchError};
use crate::issue_comment;
use crate::setup::{self, SetupError};
use crate::timeout::Failed;

/// The binary beside the wrapper that serves the step tools.
const STEP_TOOLS: &str = "steprail";

/// How long an agent CLI waits for one call to the step tools. A call runs a step's checks one after
/// another, each bounded by the timeout the repository contract gives it, so the agent CLI waits a
/// day rather than at a default of its own that knows nothing of those timeouts.
pub(crate) const STEP_TOOLS_TIMEOUT: Duration = Duration::from_hours(24);

/// What an agent CLI's next session in a checkout reads to run commands outside its sandbox, as
/// paths from the checkout's root: Claude Code's project settings, whose hooks run there, and
/// Codex's project folder, which it may read. The issue branch carries a change to them from one
/// runtime's run to another's, so every wrapper keeps every agent CLI's from its agent.
pub(crate) const AGENT_CLI_SETTINGS: &[AgentCliSetting] = &[
    AgentCliSetting::File(".claude/settings.json"),
    AgentCliSetting::File(".claude/settings.local.json"),
    AgentCliSetting::Directory(".codex"),
];

/// A path of [`AGENT_CLI_SETTINGS`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AgentCliSetting {
    File(&'static str),
    Directory(&'static str),
}

/// The file in the workdir that keeps what the last run's setup commands printed. Their output may
/// hold secrets, and the daemon posts the end of a failed run's stderr on its issue.
const SETUP_LOG: &str = "steprail-setup.log";

/// A run made ready for its agent CLI.
#[derive(Debug)]
pub(crate) struct Prepared {
    /// The folder the daemon prepared for the run, where it started the wrapper.
    pub(crate) workdir: PathBuf,
    /// The run's repository, checked out, when its project lists one.
    pub(crate) checkout: Option<Checkout>,
}

#[derive(Debug)]
pub(crate) struct Checkout {
    pub(crate) root: PathBuf,
    /// Where git keeps the checkout's history, which the agent must not write. For the worktree
    /// `multica repo checkout` makes by default, it is outside the checkout, in the daemon's cache.
    pub(crate) git_dirs: Vec<PathBuf>,
    pub(crate) base: Base,
}

impl Prepared {
    /// Where the agent CLI starts: the checkout's root, so the repository's instructions, rules,
    /// skills and hooks apply as in a local session; or the workdir when there is no repository.
    pub(crate) fn start(&self) -> &Path {
        self.checkout
            .as_ref()
            .map_or(&self.workdir, |checkout| &checkout.root)
    }

    /// The writable paths the contract at the base commit declares.
    pub(crate) fn writable(&self) -> &[Writable] {
        self.checkout
            .as_ref()
            .and_then(|checkout| checkout.base.contract.as_ref())
            .map_or(&[], |contract| &contract.writable)
    }
}

/// Why a wrapper did not start its agent CLI. It is posted on the run's issue, in the words people
/// read there.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Refusal {
    #[error(
        "이 프로젝트에는 저장소가 {0}개 있어, 어느 저장소의 `steprail.toml`을 따를지 정할 수 없습니다. Steprail의 래퍼는 저장소가 하나인 프로젝트의 이슈만 맡습니다."
    )]
    Repositories(usize),
    #[error(
        "이 프로젝트에는 로컬 폴더 자원이 있습니다. Steprail의 래퍼는 사람의 작업 폴더에서 그 자리로 도는 실행을 맡지 않습니다."
    )]
    LocalDirectory,
    #[error(
        "이 프로젝트는 저장소의 `{pinned}` 브랜치에서 일을 시작하도록 고정했습니다. Steprail은 원격의 기본 브랜치(`{default}`)를 기준으로 기준 커밋, 저장소 계약, 겹침, 풀 리퀘스트의 대상을 정하므로 이 실행을 맡지 않습니다. 프로젝트의 저장소 자원에서 고정한 ref를 지우면 맡습니다."
    )]
    PinnedBranch { pinned: String, default: String },
    #[error("기준 커밋이나 그 커밋의 저장소 계약을 읽지 못했습니다.\n\n```\n{0}\n```")]
    Base(#[from] BaseError),
    #[error(
        "준비 명령이 {} 실행을 시작하지 않았습니다. 출력은 비밀을 담을 수 있어 이슈에 올리지 않고, 데몬이 도는 기계의 작업 폴더에 있는 `steprail-setup.log`에 남겼습니다.\n\n```\n{run}\n```",
        .failed.in_korean()
    )]
    Setup { run: String, failed: Failed },
    #[error("준비 명령을 돌리지 못했습니다: {0}")]
    SetupSpawn(#[source] io::Error),
    #[error(
        "Steprail의 래퍼는 아는 인자만 에이전트 CLI에 넘깁니다. 런타임 프로필이나 에이전트 설정의 `{0}` 인자는 그 목록에 없습니다."
    )]
    Argument(String),
    #[error(
        "`--settings`의 `{0}` 설정은 Steprail이 정하는 샌드박스를 넓히거나 샌드박스 밖에서 돌 수 있어 받지 않습니다."
    )]
    Setting(String),
    #[error(
        "에이전트의 MCP 설정에 이름이 `{0}`인 서버가 둘 있습니다. `steprail`은 단계 도구의 이름입니다."
    )]
    McpServer(String),
    #[error("`{flag}` 인자로 받은 값을 읽지 못했습니다: {reason}")]
    Unreadable { flag: &'static str, reason: String },
    #[error(
        "단계 도구(`{}`)가 래퍼 옆에 없습니다. 이 저장소의 checkout에서 `cargo install --path crates/steprail-cli --locked`로 둘을 함께 설치합니다.",
        .0.display()
    )]
    StepToolsMissing(PathBuf),
    #[error("{what}의 경로가 UTF-8이 아니어서 샌드박스 설정에 적을 수 없습니다: {}", path.display())]
    Path { what: &'static str, path: PathBuf },
    #[error(
        "Steprail은 Codex 0.172.0부터 샌드박스 설정을 확인했습니다. 데몬이 도는 기계의 Codex를 올리면 이 실행을 맡습니다. 찾은 것: {0}"
    )]
    CodexVersion(String),
    #[error("Codex의 설정 `CODEX_HOME/config.toml`을 읽지 못했습니다: {0}")]
    CodexConfig(String),
    #[error("실행의 작업 폴더를 읽지 못했습니다: {0}")]
    Workdir(#[source] io::Error),
    #[error("래퍼 자신의 경로를 읽지 못했습니다: {0}")]
    WrapperPath(#[source] io::Error),
    #[error("Multica에서 실행의 이슈, 프로젝트나 checkout을 얻지 못했습니다.\n\n```\n{0}\n```")]
    Multica(#[from] MulticaError),
    #[error("checkout을 읽지 못했습니다.\n\n```\n{0}\n```")]
    Git(#[from] GitError),
    #[error("checkout을 이슈의 브랜치로 옮기지 못했습니다.\n\n```\n{0}\n```")]
    Branch(#[from] BranchError),
}

/// Prepares the run of `issue` for its agent CLI, in `workdir`. A run without an issue, such as a
/// chat, has no repository.
pub(crate) fn prepare(
    multica: &Multica,
    issue: Option<&IssueId>,
    workdir: PathBuf,
) -> Result<Prepared, Refusal> {
    let repository = match issue {
        None => None,
        Some(issue) => {
            let issue = multica.issue(issue.as_ref())?;
            match &issue.project {
                None => None,
                Some(project) => only_repository(multica.project_resources(project)?)?
                    .map(|repository| (issue.key, repository)),
            }
        }
    };
    let Some((key, repository)) = repository else {
        return Ok(Prepared {
            workdir,
            checkout: None,
        });
    };
    let git = Git::discover(&multica.checkout(&workdir, &repository)?)?;
    refuse_pinned_branch(&git, &repository)?;
    let followed = issue_branch::follow(&git, &key, issue_branch::Checkout::Run)?;
    eprintln!(
        "steprail: the run works on `{}`, {}",
        issue_branch::name(&key),
        followed.how()
    );
    let base = Base::read(&git)?;
    match &base.contract {
        None => eprintln!(
            "steprail: the base commit {} has no steprail.toml, so the run declares no setup commands or writable paths",
            base.commit.short()
        ),
        Some(contract) => setup::run(git.root(), &workdir.join(SETUP_LOG), &contract.setup)?,
    }
    Ok(Prepared {
        workdir,
        checkout: Some(Checkout {
            root: git.root().to_owned(),
            git_dirs: git.git_dirs()?,
            base,
        }),
    })
}

/// Refuses a repository the project pins to a branch other than the remote's default. The ref is
/// read as the daemon reads it, a branch of the remote first, so a tag or a commit it pins is only
/// where the checkout starts, on the default branch's line.
fn refuse_pinned_branch(git: &Git, repository: &Repository) -> Result<(), Refusal> {
    let Some(pinned) = repository
        .pinned_ref
        .as_deref()
        .map(str::trim)
        .filter(|pinned| !pinned.is_empty())
    else {
        return Ok(());
    };
    if !git.has_fetched_branch(pinned)? {
        return Ok(());
    }
    let default = git.default_branch()?;
    if pinned == default {
        Ok(())
    } else {
        Err(Refusal::PinnedBranch {
            pinned: pinned.to_owned(),
            default,
        })
    }
}

/// The one repository a project lists, or `None` when it lists none.
fn only_repository(resources: Vec<ProjectResource>) -> Result<Option<Repository>, Refusal> {
    if resources
        .iter()
        .any(|resource| matches!(resource, ProjectResource::LocalDirectory))
    {
        return Err(Refusal::LocalDirectory);
    }
    let mut repositories: Vec<Repository> = resources
        .into_iter()
        .filter_map(|resource| match resource {
            ProjectResource::Repository(repository) => Some(repository),
            ProjectResource::LocalDirectory | ProjectResource::Other(_) => None,
        })
        .collect();
    match repositories.len() {
        0 | 1 => Ok(repositories.pop()),
        count => Err(Refusal::Repositories(count)),
    }
}

/// `path` as the text an agent CLI's settings hold, refused when it is not UTF-8.
fn utf8<'a>(what: &'static str, path: &'a Path) -> Result<&'a str, Refusal> {
    path.to_str().ok_or_else(|| Refusal::Path {
        what,
        path: PathBuf::from(path),
    })
}

/// The `steprail` binary installed beside the running wrapper.
pub(crate) fn step_tools() -> Result<PathBuf, Refusal> {
    let wrapper = std::env::current_exe().map_err(Refusal::WrapperPath)?;
    let path = wrapper.with_file_name(STEP_TOOLS);
    if path.is_file() {
        Ok(path)
    } else {
        Err(Refusal::StepToolsMissing(path))
    }
}

impl From<SetupError> for Refusal {
    fn from(error: SetupError) -> Self {
        match error {
            SetupError::Failed { run, failed } => Self::Setup { run, failed },
            SetupError::Io(error) => Self::SetupSpawn(error),
        }
    }
}

/// Tells why the run did not start, on its issue when it has one, and fails.
pub(crate) fn refuse(multica: &Multica, issue: Option<&RunIssue>, refusal: &Refusal) -> ExitCode {
    eprintln!("steprail: the run was not started: {refusal}");
    if let Some(issue) = issue {
        let comment = format!(
            "{}{refusal}",
            issue_comment::opening("Steprail이 이 실행을 시작하지 않았습니다.", None)
        );
        if let Err(error) = multica.comment(&issue.issue, issue.trigger_comment.as_ref(), &comment)
        {
            eprintln!("steprail: the refusal could not be posted on the issue: {error}");
        }
    }
    ExitCode::FAILURE
}

/// Fails before the run's issue is known, so only the wrapper's stderr can say why.
pub(crate) fn fail(error: &dyn std::error::Error) -> ExitCode {
    eprintln!("steprail: {error}");
    ExitCode::FAILURE
}

/// Replaces this process with `command`, which keeps the daemon's stdin and stdout.
pub(crate) fn exec(mut command: Command) -> ExitCode {
    let error = command.exec();
    eprintln!(
        "steprail: cannot start `{}`: {error}",
        command.get_program().to_string_lossy()
    );
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) {
        let output = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
    }

    #[test]
    fn a_run_pinned_to_a_branch_other_than_the_default_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        git(
            root,
            &["init", "--quiet", "--initial-branch=main", "origin"],
        );
        let origin = root.join("origin");
        git(
            &origin,
            &[
                "-c",
                "user.name=Someone",
                "-c",
                "user.email=someone@example.com",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--quiet",
                "--allow-empty",
                "--message",
                "start",
            ],
        );
        git(&origin, &["branch", "release"]);
        git(&origin, &["tag", "v1"]);
        git(
            root,
            &["clone", "--quiet", origin.to_str().unwrap(), "work"],
        );
        let work = Git::discover(&root.join("work")).unwrap();
        let pinned = |pinned: Option<&str>| {
            refuse_pinned_branch(
                &work,
                &Repository {
                    url: "https://example.com/app.git".to_owned(),
                    pinned_ref: pinned.map(str::to_owned),
                },
            )
        };
        for starts_on_the_default_line in [None, Some(" "), Some("main"), Some("v1")] {
            assert!(
                pinned(starts_on_the_default_line).is_ok(),
                "{starts_on_the_default_line:?}"
            );
        }
        assert!(matches!(
            pinned(Some("release")),
            Err(Refusal::PinnedBranch { pinned, default }) if pinned == "release" && default == "main"
        ));
    }

    fn repository(url: &str) -> ProjectResource {
        ProjectResource::Repository(Repository {
            url: url.to_owned(),
            pinned_ref: None,
        })
    }

    #[test]
    fn a_run_takes_the_one_repository_its_project_lists() {
        assert!(matches!(only_repository(vec![]), Ok(None)));
        assert!(matches!(
            only_repository(vec![ProjectResource::Other("notion_page".to_owned()), repository("a")]),
            Ok(Some(Repository { url, .. })) if url == "a"
        ));
        assert!(matches!(
            only_repository(vec![repository("a"), repository("b")]),
            Err(Refusal::Repositories(2))
        ));
        assert!(matches!(
            only_repository(vec![repository("a"), ProjectResource::LocalDirectory]),
            Err(Refusal::LocalDirectory)
        ));
    }
}
