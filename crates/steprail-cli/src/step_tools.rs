use std::fmt::Write as _;
use std::io;
use std::num::NonZeroU32;

use steprail_contract::{ContractError, RepoContract, StepTrailers};
use steprail_multica::{
    ActorType, Comment, CommentId, Issue, IssueKey, Multica, MulticaError, RunContext, RunId,
};

use crate::checks::{self, Checked, Failure};
use crate::git::{CommitSha, Git, GitError, LoggedCommit};
use crate::step_report::{self, StepReport};

/// What a local session's branch is named: this prefix and the issue's key. The name is what links
/// the session to its issue, so the link survives a restart and another machine.
const LOCAL_BRANCH_PREFIX: &str = "steprail/";

/// How many of an issue's most recently active comment threads `open_issue` shows.
const RECENT_THREADS: NonZeroU32 = NonZeroU32::new(10).expect("ten is not zero");

/// The step tools' work in one checkout: linking the session to an issue and ending each step.
/// They keep no state of their own: the issue is read from the branch or the run, and the last
/// step from the trailers in `git log`.
#[derive(Debug)]
pub(crate) struct StepTools {
    git: Git,
    multica: Multica,
    /// The run the tools serve, or `None` in a local session.
    run: Option<RunContext>,
}

/// Why a step tool did not do what it was asked, told to the agent.
#[derive(Debug, thiserror::Error)]
pub(crate) enum StepError {
    #[error(
        "this session is not linked to an issue: call open_issue with the issue's key, or create_issue for new work"
    )]
    NotLinked,
    #[error("this Multica run has no issue, so there is no issue to link or report to")]
    RunWithoutIssue,
    #[error(
        "a Multica run works on the issue it was started for; create_issue is for local sessions"
    )]
    CreateInRun,
    #[error("this Multica run works on {run_issue}, not on {asked}")]
    OtherIssueInRun {
        run_issue: IssueKey,
        asked: IssueKey,
    },
    #[error("the step title is blank or spans lines; it becomes the commit subject")]
    Title,
    #[error("HEAD is detached, so there is no branch to commit the step on")]
    Detached,
    #[error(
        "`refs/remotes/origin/HEAD` is not set, so the base commit is unknown; run `git remote set-head origin --auto`"
    )]
    NoRemoteHead,
    #[error("`{file}` at the base commit {base} cannot be read: {source}", file = RepoContract::FILE)]
    Contract {
        base: CommitSha,
        source: ContractError,
    },
    #[error("no file changed since the last commit, so there is no step to commit")]
    NothingChanged,
    #[error("{0}")]
    CheckFailed(Box<Failure>),
    #[error("cannot run the checks: {0}")]
    Checks(#[source] io::Error),
    #[error(
        "the checks passed, but the commit was refused, by the repository's hooks or by git; fix what it says and call finish_step again:\n{0}"
    )]
    CommitRefused(GitError),
    #[error(
        "created {key}, but could not move to its branch: {source}\ncall open_issue with {key} once that is fixed"
    )]
    BranchNotMade { key: IssueKey, source: GitError },
    #[error(transparent)]
    Git(#[from] GitError),
    #[error(transparent)]
    Multica(#[from] MulticaError),
}

/// The issue a session is linked to, and where a step report on it goes.
struct Linked {
    issue: Issue,
    run: Option<RunId>,
    /// The comment a run must answer under, when a comment started it.
    reply_to: Option<CommentId>,
}

/// How `open_issue` got the session onto the issue's branch.
enum Moved {
    Stayed,
    Switched,
    TrackedRemote,
    Created { from: Option<String> },
}

impl StepTools {
    pub(crate) fn new(git: Git, multica: Multica, run: Option<RunContext>) -> Self {
        Self { git, multica, run }
    }

    /// Creates an issue and links the session to it on a new branch from HEAD.
    pub(crate) fn create_issue(
        &self,
        title: &str,
        description: &str,
        project: &str,
    ) -> Result<String, StepError> {
        if self.run.is_some() {
            return Err(StepError::CreateInRun);
        }
        let from = self.git.current_branch()?;
        let issue = self.multica.create_issue(title, description, project)?;
        let branch = local_branch(&issue.key);
        self.git
            .switch_new(&branch)
            .map_err(|source| StepError::BranchNotMade {
                key: issue.key.clone(),
                source,
            })?;
        Ok(format!(
            "Created {key} ({id}) and linked this session to it on the new branch `{branch}`, {from}. \
             Uncommitted changes came along. End each step with finish_step.",
            key = issue.key,
            id = issue.id,
            from = created_from(from.as_deref()),
        ))
    }

    /// Reads an issue with its recent comments and links the session to it.
    pub(crate) fn open_issue(&self, key: Option<&str>) -> Result<String, StepError> {
        let (issue, moved) = match (&self.run, key) {
            (Some(_), key) => {
                let linked = self.linked()?;
                if let Some(key) = key {
                    let asked = self.multica.issue(key)?;
                    if asked.id != linked.issue.id {
                        return Err(StepError::OtherIssueInRun {
                            run_issue: linked.issue.key,
                            asked: asked.key,
                        });
                    }
                }
                (linked.issue, Moved::Stayed)
            }
            (None, None) => (self.linked()?.issue, Moved::Stayed),
            (None, Some(key)) => {
                let issue = self.multica.issue(key)?;
                let moved = self.move_to(&local_branch(&issue.key))?;
                (issue, moved)
            }
        };
        let comments = self.multica.recent_comments(&issue.id, RECENT_THREADS)?;
        let branch = self.git.current_branch()?;
        Ok(describe(&issue, branch.as_deref(), &moved, &comments))
    }

    /// Ends a step: runs the checks, commits with the trailers, pushes and reports on the issue.
    pub(crate) fn finish_step(&self, title: &str, summary: &str) -> Result<String, StepError> {
        let title = title.trim();
        if title.is_empty() || title.contains('\n') {
            return Err(StepError::Title);
        }
        let linked = self.linked()?;
        let branch = self.git.current_branch()?.ok_or(StepError::Detached)?;
        let base = self.git.base_commit()?.ok_or(StepError::NoRemoteHead)?;
        let contract = self.contract_at(&base)?;
        if !self.git.has_changes()? {
            return Err(StepError::NothingChanged);
        }
        let outside_commits = self.outside_commits(&base, &linked)?;
        let declared = contract
            .as_ref()
            .map_or(&[][..], |contract| &contract.checks);
        let passed = match checks::run(self.git.root(), declared).map_err(StepError::Checks)? {
            Checked::AllPassed(passed) => passed,
            Checked::Failed(failure) => return Err(StepError::CheckFailed(Box::new(failure))),
        };

        let trailers = StepTrailers {
            issue: linked.issue.id.to_string(),
            run: linked.run.as_ref().map(ToString::to_string),
        };
        let message = match summary.trim() {
            "" => title.to_owned(),
            body => format!("{title}\n\n{body}"),
        };
        let commit = self
            .git
            .commit_all(&message, &trailers.lines())
            .map_err(StepError::CommitRefused)?;
        let pushed = self.git.push(&branch);
        let report = StepReport {
            title,
            summary,
            commit: &commit,
            branch: &branch,
            checks: match contract {
                None => step_report::Checks::NoContract,
                Some(_) => step_report::Checks::Passed(&passed),
            },
            push: match pushed {
                Ok(()) => step_report::Push::Pushed,
                Err(_) => step_report::Push::Failed,
            },
            outside_commits: &outside_commits,
        };
        let posted = self.multica.comment(
            &linked.issue.id,
            linked.reply_to.as_ref(),
            &report.to_string(),
        );
        Ok(tell_finished(&report, &pushed, &posted, &linked.issue.key))
    }

    /// The repository contract at `base`, or `None` when `base` has no `steprail.toml`.
    fn contract_at(&self, base: &CommitSha) -> Result<Option<RepoContract>, StepError> {
        self.git
            .file_at(base, RepoContract::FILE)?
            .map(|text| {
                RepoContract::parse(&text).map_err(|source| StepError::Contract {
                    base: base.clone(),
                    source,
                })
            })
            .transpose()
    }

    /// The issue the session is linked to: the run's issue in a run, or the issue a local
    /// session's branch is named for.
    fn linked(&self) -> Result<Linked, StepError> {
        if let Some(run) = &self.run {
            let run_issue = self
                .multica
                .run_issue(run)?
                .ok_or(StepError::RunWithoutIssue)?;
            return Ok(Linked {
                issue: self.multica.issue(run_issue.issue.as_ref())?,
                run: Some(run.run.clone()),
                reply_to: run_issue.trigger_comment,
            });
        }
        let branch = self.git.current_branch()?;
        let key = branch
            .as_deref()
            .and_then(|branch| branch.strip_prefix(LOCAL_BRANCH_PREFIX))
            .filter(|key| !key.is_empty())
            .ok_or(StepError::NotLinked)?;
        Ok(Linked {
            issue: self.multica.issue(key)?,
            run: None,
            reply_to: None,
        })
    }

    /// Moves to `branch`: the local one if there is one, else the remote's, else a new one from
    /// HEAD.
    fn move_to(&self, branch: &str) -> Result<Moved, StepError> {
        let current = self.git.current_branch()?;
        if current.as_deref() == Some(branch) {
            return Ok(Moved::Stayed);
        }
        if self.git.has_local_branch(branch)? {
            self.git.switch(branch)?;
            return Ok(Moved::Switched);
        }
        if self.git.has_remote_branch(branch)? {
            self.git.switch_remote(branch)?;
            return Ok(Moved::TrackedRemote);
        }
        self.git.switch_new(branch)?;
        Ok(Moved::Created { from: current })
    }

    /// The commits since the linked issue's last step commit, or since the base commit, that carry
    /// no `Steprail-Issue` trailer, newest first. A commit with another issue's trailer is a step
    /// commit of that issue, as on a branch stacked on another, and is not counted.
    fn outside_commits(
        &self,
        base: &CommitSha,
        linked: &Linked,
    ) -> Result<Vec<LoggedCommit>, StepError> {
        let issue = linked.issue.id.as_ref();
        Ok(self
            .git
            .commits_since(base)?
            .into_iter()
            .take_while(|commit| !commit.issues.iter().any(|value| value == issue))
            .filter(|commit| commit.issues.is_empty())
            .collect())
    }
}

/// What `finish_step` tells the agent once the step is committed.
fn tell_finished(
    report: &StepReport<'_>,
    pushed: &Result<(), GitError>,
    posted: &Result<(), MulticaError>,
    key: &IssueKey,
) -> String {
    let mut told = format!("Committed {} on `{}`", report.commit.short(), report.branch);
    match pushed {
        Ok(()) => told.push_str(" and pushed it."),
        Err(error) => {
            let _ = write!(
                told,
                ", but could not push it, so it is only in this checkout:\n{error}\n"
            );
        }
    }
    match report.checks {
        step_report::Checks::NoContract => {
            let _ = write!(
                told,
                "\nNo checks ran: the base commit has no `{}`.",
                RepoContract::FILE
            );
        }
        step_report::Checks::Passed([]) => {
            told.push_str("\nNo checks ran: the repository contract declares none.");
        }
        step_report::Checks::Passed(passed) => {
            let _ = write!(told, "\nChecks passed: {}.", checks::list(passed));
        }
    }
    match posted {
        Ok(()) => {
            let _ = write!(told, "\nPosted the step report on {key}.");
        }
        Err(error) => {
            let _ = write!(told, "\nCould not post the step report on {key}: {error}");
        }
    }
    match report.outside_commits.len() {
        0 => {}
        1 => told.push_str(
            "\n1 commit since the last step was made outside the step tools, and the step report lists it. \
             Commit only through finish_step.",
        ),
        count => {
            let _ = write!(
                told,
                "\n{count} commits since the last step were made outside the step tools, and the step report lists them. \
                 Commit only through finish_step."
            );
        }
    }
    told
}

fn local_branch(key: &IssueKey) -> String {
    format!("{LOCAL_BRANCH_PREFIX}{key}")
}

fn created_from(branch: Option<&str>) -> String {
    branch.map_or_else(
        || "started from the detached HEAD".to_owned(),
        |branch| format!("started from `{branch}`"),
    )
}

/// An issue as the agent reads it from `open_issue`.
fn describe(issue: &Issue, branch: Option<&str>, moved: &Moved, comments: &[Comment]) -> String {
    let mut text = format!(
        "{key}: {title}\nStatus: {status}\nId: {id}\n",
        key = issue.key,
        title = issue.title,
        status = issue.status,
        id = issue.id,
    );
    let branch = branch.map_or_else(
        || "a detached HEAD".to_owned(),
        |branch| format!("`{branch}`"),
    );
    let _ = writeln!(
        text,
        "Branch: {branch}, {}",
        match moved {
            Moved::Stayed => "where the session already was".to_owned(),
            Moved::Switched => "the existing local branch".to_owned(),
            Moved::TrackedRemote => "fetched from the remote, where someone pushed it".to_owned(),
            Moved::Created { from } => format!("created now, {}", created_from(from.as_deref())),
        }
    );
    let description = issue.description.trim();
    let _ = write!(
        text,
        "\nDescription:\n{}\n",
        if description.is_empty() {
            "(none)"
        } else {
            description
        }
    );
    if comments.is_empty() {
        text.push_str("\nNo comments.\n");
        return text;
    }
    let _ = writeln!(
        text,
        "\nComments of the {RECENT_THREADS} most recently active threads, as Multica lists them:"
    );
    for comment in comments {
        let author = match &comment.author {
            ActorType::Member => "a member",
            ActorType::Agent => "an agent",
            ActorType::System => "Multica",
            ActorType::Other(kind) => kind.as_str(),
        };
        let _ = write!(
            text,
            "\n- {} by {author} at {}",
            comment.id, comment.created_at
        );
        if let Some(parent) = &comment.parent {
            let _ = write!(text, ", replying to {parent}");
        }
        text.push_str(":\n");
        for line in comment.content.trim().lines() {
            let _ = writeln!(text, "  {line}");
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::*;

    /// A `multica` that answers `issue get` with one issue and keeps the comment it is given.
    const FAKE_MULTICA: &str = r#"#!/bin/sh
case "$1 $2" in
  "issue get") printf '%s' '{"id": "issue-9", "identifier": "APP-12", "title": "Sign-in", "description": null, "status": "todo", "project_id": "project-3"}' ;;
  "issue comment") cat > "$(dirname "$0")/comment.md" ;;
  *) echo "unexpected: $*" >&2; exit 1 ;;
esac
"#;

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    /// A checkout on `steprail/APP-12` cloned from a bare remote whose default branch has
    /// `contract` as its `steprail.toml`, and a fake `multica` beside it.
    fn checkout(root: &Path, contract: &str) -> (PathBuf, StepTools) {
        let remote = root.join("remote.git");
        let work = root.join("work");
        git(
            root,
            &[
                "init",
                "--quiet",
                "--bare",
                "--initial-branch=main",
                "remote.git",
            ],
        );
        git(
            root,
            &["clone", "--quiet", remote.to_str().unwrap(), "work"],
        );
        for setting in [
            ["user.name", "Someone"],
            ["user.email", "someone@example.com"],
            ["commit.gpgsign", "false"],
        ] {
            git(&work, &["config", setting[0], setting[1]]);
        }
        fs::write(work.join("steprail.toml"), contract).unwrap();
        git(&work, &["add", "--all"]);
        git(&work, &["commit", "--quiet", "--message", "start"]);
        git(&work, &["push", "--quiet", "origin", "main"]);
        git(&work, &["remote", "set-head", "origin", "--auto"]);
        git(&work, &["switch", "--quiet", "--create", "steprail/APP-12"]);

        let multica = root.join("multica");
        fs::write(&multica, FAKE_MULTICA).unwrap();
        fs::set_permissions(&multica, fs::Permissions::from_mode(0o755)).unwrap();
        let tools = StepTools::new(Git::discover(&work).unwrap(), Multica::new(multica), None);
        (work, tools)
    }

    #[test]
    fn a_step_commits_only_after_its_checks_pass() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(
            root.path(),
            "version = 0\n[[checks]]\nname = \"tidy\"\nrun = \"! test -e untidy\"\n",
        );
        assert!(matches!(
            tools.finish_step("Add sign-in", ""),
            Err(StepError::NothingChanged)
        ));

        fs::write(work.join("untidy"), "x").unwrap();
        let Err(StepError::CheckFailed(failure)) = tools.finish_step("Add sign-in", "") else {
            panic!("the step committed although its check failed");
        };
        assert_eq!(failure.name.as_ref(), "tidy");
        assert_eq!(
            git(&work, &["rev-list", "--count", "origin/main..HEAD"]),
            "0\n"
        );

        fs::remove_file(work.join("untidy")).unwrap();
        fs::write(work.join("sign-in.txt"), "form").unwrap();
        let told = tools
            .finish_step("Add sign-in", "The form posts to the session endpoint.")
            .unwrap();
        assert!(told.contains("and pushed it."), "{told}");
        assert!(told.contains("Checks passed: tidy ("), "{told}");
        assert_eq!(
            git(&work, &["log", "-1", "--format=%s%n%n%b"]),
            "Add sign-in\n\nThe form posts to the session endpoint.\n\nSteprail-Issue: issue-9\n\n"
        );
        assert_eq!(
            git(&work, &["rev-parse", "origin/steprail/APP-12"]),
            git(&work, &["rev-parse", "HEAD"])
        );
        let report = fs::read_to_string(root.path().join("comment.md")).unwrap();
        assert!(report.starts_with("### 단계: Add sign-in\n"), "{report}");
        assert!(report.contains("- 검사: `tidy` 통과("), "{report}");
    }

    #[test]
    fn commits_made_outside_the_step_tools_are_reported() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        fs::write(work.join("one.txt"), "1").unwrap();
        tools.finish_step("One", "").unwrap();

        fs::write(work.join("two.txt"), "2").unwrap();
        git(&work, &["add", "--all"]);
        git(&work, &["commit", "--quiet", "--message", "by hand"]);
        fs::write(work.join("three.txt"), "3").unwrap();
        let told = tools.finish_step("Three", "").unwrap();
        assert!(
            told.contains("1 commit since the last step was made outside the step tools"),
            "{told}"
        );
        let report = fs::read_to_string(root.path().join("comment.md")).unwrap();
        assert!(
            report.contains("- 검사: 저장소 계약이 선언한 검사가 없습니다.\n"),
            "{report}"
        );
        assert!(report.contains("커밋이 1개 있습니다."), "{report}");
        assert!(report.contains(" by hand\n"), "{report}");
    }

    #[test]
    fn a_step_needs_a_linked_issue_and_an_invalid_contract_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\nunknown = 1\n");
        fs::write(work.join("a.txt"), "a").unwrap();
        assert!(matches!(
            tools.finish_step("A", ""),
            Err(StepError::Contract { .. })
        ));
        git(&work, &["switch", "--quiet", "--create", "elsewhere"]);
        assert!(matches!(
            tools.finish_step("A", ""),
            Err(StepError::NotLinked)
        ));
        assert!(matches!(
            tools.finish_step("two\nlines", ""),
            Err(StepError::Title)
        ));
    }
}
