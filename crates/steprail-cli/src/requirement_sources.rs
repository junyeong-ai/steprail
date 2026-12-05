//! The repository's requirement sources: what its contract's requirements command prints for the
//! linked issue, read at the head of the base branch as the remote has it now, and how that stands
//! to the latest plan revision.

use std::fmt;
use std::io;
use std::process::Command;
use std::time::Duration;

use steprail_contract::{PullRequestCommand, RequirementsCommand};
use steprail_process::{Captured, output_within};

use crate::git::{Git, GitError};
use crate::output;
use crate::plan_revision::{PlanRevision, Sources};
use crate::timeout::Failed;

/// The issue and the branches the command is told of.
pub(crate) struct Asked<'a> {
    pub(crate) issue_key: &'a str,
    pub(crate) issue_branch: &'a str,
    pub(crate) base_branch: &'a str,
}

/// Why the requirement sources could not be read.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Unread {
    #[error(
        "the base branch `{branch}` could not be fetched to read the requirement sources at its head: {source}"
    )]
    Fetch { branch: String, source: GitError },
    #[error("the requirements command could not be started: {0}")]
    Spawn(#[source] io::Error),
    #[error("the requirements command {failed}. Its output:\n{output}")]
    Failed { failed: Failed, output: String },
}

/// Reads the requirement sources: fetches `asked`'s base branch and runs `command` at the
/// checkout's root, telling it the commit the base branch is at, and digests what it prints.
pub(crate) fn read(
    git: &Git,
    command: &RequirementsCommand,
    asked: &Asked<'_>,
) -> Result<Sources, Unread> {
    let fetch_failed = |source| Unread::Fetch {
        branch: asked.base_branch.to_owned(),
        source,
    };
    git.fetch_branches(&[asked.base_branch])
        .map_err(fetch_failed)?;
    let head = git.fetched_head(asked.base_branch).map_err(fetch_failed)?;
    let mut run = Command::new("sh");
    // The same variables the pull request command reads, and the head the sources are read at.
    run.arg("-c")
        .arg(command.run.as_ref())
        .current_dir(git.root())
        .env(
            RequirementsCommand::BASE_BRANCH_HEAD_VARIABLE,
            head.to_string(),
        )
        .env(PullRequestCommand::ISSUE_KEY_VARIABLE, asked.issue_key)
        .env(
            PullRequestCommand::ISSUE_BRANCH_VARIABLE,
            asked.issue_branch,
        )
        .env(PullRequestCommand::BASE_BRANCH_VARIABLE, asked.base_branch);
    let limit =
        Duration::try_from(command.timeout.duration()).expect("a timeout is a positive duration");
    match output_within(&mut run, None, limit).map_err(Unread::Spawn)? {
        Captured::TimedOut => Err(Unread::Failed {
            failed: Failed::TimedOut(command.timeout),
            output: String::new(),
        }),
        Captured::Exited(printed) if printed.status.success() => Ok(Sources::of(&printed.stdout)),
        Captured::Exited(printed) => {
            let mut written = printed.stdout;
            written.extend(printed.stderr);
            Err(Unread::Failed {
                failed: Failed::Exited(printed.status),
                output: output::tail(&written),
            })
        }
    }
}

/// How the requirement sources stand to the latest plan revision when they no longer match it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Drift {
    /// Plan revision `number` recorded other sources.
    Changed { number: u32 },
    /// Plan revision `number` records none: it was posted before the contract declared them.
    Unrecorded { number: u32 },
}

/// How `now` stands to `latest`, or `None` when they match or there is no plan revision to bind.
pub(crate) fn drift(latest: Option<&PlanRevision>, now: &Sources) -> Option<Drift> {
    let latest = latest?;
    match &latest.sources {
        Some(recorded) if recorded == now => None,
        Some(_) => Some(Drift::Changed {
            number: latest.number,
        }),
        None => Some(Drift::Unrecorded {
            number: latest.number,
        }),
    }
}

impl Drift {
    /// What the people following the issue read of it.
    pub(crate) fn in_korean(self) -> String {
        match self {
            Self::Changed { number } => {
                format!("플랜 리비전 {number} 뒤에 저장소의 요구사항 출처가 바뀌었습니다.")
            }
            Self::Unrecorded { number } => {
                format!("플랜 리비전 {number}은 저장소의 요구사항 출처를 기록하지 않았습니다.")
            }
        }
    }
}

/// As the agent reads it, ending with what to do.
impl fmt::Display for Drift {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Changed { number } => write!(
                f,
                "the repository's requirement sources changed after plan revision {number}"
            )?,
            Self::Unrecorded { number } => write!(
                f,
                "plan revision {number} records no digest of the repository's requirement sources, having been posted before the contract declared them"
            )?,
        }
        f.write_str("; read the sources as they are now and post a plan revision for them")
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use steprail_contract::RepoContract;
    use steprail_multica::{Actor, Comment, CommentId, TimelineEntry};

    use super::*;
    use crate::plan_revision;

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    fn command(run: &str) -> RequirementsCommand {
        RepoContract::parse(&format!(
            "version = 0\n[requirements]\nrun = {run:?}\ntimeout = \"10s\"\n"
        ))
        .unwrap()
        .requirements
        .unwrap()
    }

    const ASKED: Asked<'static> = Asked {
        issue_key: "APP-12",
        issue_branch: "steprail/APP-12",
        base_branch: "main",
    };

    #[test]
    fn the_sources_are_read_at_the_base_branch_head_the_remote_has_now() {
        let root = tempfile::tempdir().unwrap();
        git(
            root.path(),
            &[
                "init",
                "--quiet",
                "--bare",
                "--initial-branch=main",
                "remote.git",
            ],
        );
        for clone in ["ours", "theirs"] {
            git(root.path(), &["clone", "--quiet", "remote.git", clone]);
        }
        let commit = |dir: &Path, criteria: &str| {
            std::fs::write(dir.join("criteria.md"), format!("{criteria}\n")).unwrap();
            git(dir, &["add", "criteria.md"]);
            git(
                dir,
                &[
                    "-c",
                    "user.name=Someone",
                    "-c",
                    "user.email=someone@example.com",
                    "commit",
                    "--quiet",
                    "--message",
                    criteria,
                ],
            );
            git(dir, &["push", "--quiet", "origin", "HEAD:main"]);
        };
        let (ours, theirs) = (root.path().join("ours"), root.path().join("theirs"));
        commit(&theirs, "Sign in with Google.");
        git(&ours, &["pull", "--quiet", "origin", "main"]);
        let reader = command(
            "git show \"$STEPRAIL_BASE_BRANCH_HEAD:criteria.md\"; echo \"$STEPRAIL_ISSUE_KEY $STEPRAIL_ISSUE_BRANCH $STEPRAIL_BASE_BRANCH\"",
        );
        let checkout = Git::discover(&ours).unwrap();
        let first = read(&checkout, &reader, &ASKED).unwrap();
        assert_eq!(
            first,
            Sources::of(b"Sign in with Google.\nAPP-12 steprail/APP-12 main\n")
        );

        commit(&theirs, "Sign in with Google or GitHub.");
        let second = read(&checkout, &reader, &ASKED).unwrap();
        assert_ne!(second, first);
        assert_eq!(
            std::fs::read_to_string(ours.join("criteria.md")).unwrap(),
            "Sign in with Google.\n"
        );

        let Err(Unread::Failed { output, .. }) =
            read(&checkout, &command("echo gone >&2; exit 4"), &ASKED)
        else {
            panic!("a failing command gave sources");
        };
        assert_eq!(output, "gone\n");
    }

    #[test]
    fn the_sources_drift_from_a_revision_that_recorded_others_or_none() {
        let revision = |sources: Option<Sources>| {
            let rendered = plan_revision::render(
                &plan_revision::Draft {
                    key: &"APP-12".into(),
                    number: 2,
                    requirements: &plan_revision::Requirements::of(""),
                    sources: sources.as_ref(),
                    plan: "1. Add the form.",
                    related: &[],
                    approval: None,
                },
                None,
            );
            let at = jiff::Timestamp::UNIX_EPOCH;
            let entry = TimelineEntry::Comment(Comment {
                id: CommentId::from("comment-1"),
                author: Actor::System,
                parent: None,
                content: rendered,
                created_at: at,
                updated_at: at,
                deleted: false,
                resolved: false,
                revision: None,
            });
            plan_revision::revisions(&[entry]).unwrap().remove(0)
        };
        let now = Sources::of(b"2");
        assert_eq!(drift(None, &now), None);
        assert_eq!(drift(Some(&revision(Some(now.clone()))), &now), None);
        assert_eq!(
            drift(Some(&revision(Some(Sources::of(b"1")))), &now),
            Some(Drift::Changed { number: 2 })
        );
        assert_eq!(
            drift(Some(&revision(None)), &now),
            Some(Drift::Unrecorded { number: 2 })
        );
    }
}
