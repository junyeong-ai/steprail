//! What a wrapper does before it becomes its agent CLI, whichever agent CLI that is: find the run's
//! issue and repository, check the repository out through the daemon, read the repository contract
//! at the base commit and run its setup commands. A run the wrapper cannot prepare as the contract
//! says is refused on its issue rather than started with less than the contract asks.

pub(crate) mod claude;

use std::fmt;
use std::fs::File;
use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, ExitStatus, Stdio};
use std::time::Duration;

use steprail_contract::{SetupCommand, Timeout, Writable};
use steprail_multica::{IssueId, Multica, MulticaError, ProjectResource, Repository, RunIssue};

use crate::base_commit::{Base, BaseError};
use crate::git::{Git, GitError};
use crate::timeout::{Finished, run_within};

/// The binary beside the wrapper that serves the step tools.
const STEP_TOOLS: &str = "steprail";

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
    #[error("기준 커밋이나 그 커밋의 저장소 계약을 읽지 못했습니다.\n\n```\n{0}\n```")]
    Base(#[from] BaseError),
    #[error(
        "준비 명령이 {ended} 실행을 시작하지 않았습니다. 출력은 비밀을 담을 수 있어 이슈에 올리지 않고, 데몬이 도는 기계의 작업 폴더에 있는 `steprail-setup.log`에 남겼습니다.\n\n```\n{run}\n```"
    )]
    Setup { run: String, ended: SetupEnded },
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
    #[error("`{flag}`로 받은 값을 읽지 못했습니다: {reason}")]
    Unreadable { flag: &'static str, reason: String },
    #[error(
        "단계 도구 `{}`이 래퍼 옆에 없습니다. 이 저장소의 checkout에서 `cargo install --path crates/steprail-cli --locked`로 둘을 함께 설치합니다.",
        .0.display()
    )]
    StepToolsMissing(PathBuf),
    #[error("{what}의 경로가 UTF-8이 아니어서 샌드박스 설정에 적을 수 없습니다: {}", path.display())]
    Path { what: &'static str, path: PathBuf },
    #[error("실행의 작업 폴더를 읽지 못했습니다: {0}")]
    Workdir(#[source] io::Error),
    #[error("래퍼 자신의 경로를 읽지 못했습니다: {0}")]
    WrapperPath(#[source] io::Error),
    #[error("Multica에서 실행의 이슈, 프로젝트나 checkout을 얻지 못했습니다.\n\n```\n{0}\n```")]
    Multica(#[from] MulticaError),
    #[error("checkout을 읽지 못했습니다.\n\n```\n{0}\n```")]
    Git(#[from] GitError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SetupEnded {
    Exited(ExitStatus),
    TimedOut(Timeout),
}

impl fmt::Display for SetupEnded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exited(status) => match status.code() {
                Some(code) => write!(f, "실패해(종료 코드 {code})"),
                None => f.write_str("시그널을 받고 끝나"),
            },
            Self::TimedOut(timeout) => write!(f, "제한 시간({:#})을 넘겨", timeout.duration()),
        }
    }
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
        Some(issue) => match multica.issue(issue.as_ref())?.project {
            None => None,
            Some(project) => only_repository(multica.project_resources(&project)?)?,
        },
    };
    let Some(repository) = repository else {
        return Ok(Prepared {
            workdir,
            checkout: None,
        });
    };
    let git = Git::discover(&multica.checkout(&workdir, &repository)?)?;
    let base = Base::read(&git)?;
    match &base.contract {
        None => eprintln!(
            "steprail: the base commit {} has no steprail.toml, so the run declares no setup commands or writable paths",
            base.commit.short()
        ),
        Some(contract) => setup(git.root(), &workdir.join(SETUP_LOG), &contract.setup)?,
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

/// Runs the setup commands in order at `root`, outside the sandbox, keeping what they print in
/// `log`. The wrapper's stderr names each command, and its stdout carries the agent CLI's protocol
/// to the daemon, so neither gets their output.
fn setup(root: &Path, log: &Path, commands: &[SetupCommand]) -> Result<(), Refusal> {
    if commands.is_empty() {
        return Ok(());
    }
    let mut kept = File::create(log).map_err(Refusal::SetupSpawn)?;
    for command in commands {
        let limit = Duration::try_from(command.timeout.duration())
            .expect("a timeout is a positive duration");
        eprintln!("steprail: setup: {}", command.run.as_ref());
        writeln!(kept, "$ {}", command.run.as_ref()).map_err(Refusal::SetupSpawn)?;
        let output = || {
            kept.try_clone()
                .map(Stdio::from)
                .map_err(Refusal::SetupSpawn)
        };
        let finished = run_within(
            Command::new("sh")
                .arg("-c")
                .arg(command.run.as_ref())
                .current_dir(root)
                .stdin(Stdio::null())
                .stdout(output()?)
                .stderr(output()?),
            limit,
        )
        .map_err(Refusal::SetupSpawn)?;
        let ended = match finished {
            Finished::Exited(status) if status.success() => continue,
            Finished::Exited(status) => SetupEnded::Exited(status),
            Finished::TimedOut => SetupEnded::TimedOut(command.timeout),
        };
        return Err(Refusal::Setup {
            run: command.run.as_ref().to_owned(),
            ended,
        });
    }
    Ok(())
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

/// Tells why the run did not start, on its issue when it has one, and fails.
pub(crate) fn refuse(multica: &Multica, issue: Option<&RunIssue>, refusal: &Refusal) -> ExitCode {
    eprintln!("steprail: the run was not started: {refusal}");
    if let Some(issue) = issue {
        let comment = format!("Steprail이 이 실행을 시작하지 않았습니다.\n\n{refusal}");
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
