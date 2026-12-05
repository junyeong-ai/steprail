//! Stacking: when the remote refuses a push because the issue branch there holds commits this
//! checkout lacks, another writer's, the step tools rebase this checkout's unpushed commits onto
//! them, and push what stacked only once the checks pass on the combined work. What cannot stack
//! is not pushed: a local session's branch stays as it was, for its person to bring together with
//! git, while a run's moves to the remote's with its unpushed commits set aside, since a run's
//! agent cannot use git, and Multica hands a checkout with uncommitted changes to the next run as
//! it is, whose wrapper could not follow the remote past them.

use std::fmt;

use crate::git::{CommitSha, Git, GitError, LoggedCommit, Stacking};

/// What became of a push the remote refused.
#[derive(Debug)]
pub(crate) enum Refused {
    /// The remote's branch holds nothing this checkout lacks, or could not be fetched, so the push
    /// failed for a reason of its own, which its error says.
    Unexplained,
    /// The remote's branch held these commits, and this checkout's unpushed commits follow them
    /// now.
    Stacked(Vec<LoggedCommit>),
    /// This checkout's unpushed commits could not follow them.
    Unstacked(Box<Unstacked>),
}

/// After the remote refused `branch`, fetches it and, when it holds commits this checkout lacks,
/// stacks the unpushed commits on them. When they cannot stack, a local session keeps its branch
/// as it was before the call that named `call`, undoing `made`, the step commit that call made,
/// if any, so its changes are uncommitted again; a run sets the unpushed commits aside and moves to
/// the remote's branch.
pub(crate) fn after_refusal(
    git: &Git,
    branch: &str,
    made: Option<&CommitSha>,
    in_run: bool,
    call: &'static str,
) -> Result<Refused, GitError> {
    if git.fetch_branch(branch).is_err() {
        return Ok(Refused::Unexplained);
    }
    let received = git.lacked_commits(branch)?;
    if received.is_empty() {
        return Ok(Refused::Unexplained);
    }
    let why = match git.stack_on_remote(branch) {
        Ok(Stacking::Stacked) => return Ok(Refused::Stacked(received)),
        Ok(Stacking::Conflicted(paths)) => Unstackable::Conflicted(paths),
        Err(error) => Unstackable::Failed(error),
    };
    let left = if in_run {
        let set_aside = git.unpushed_commits(branch)?;
        git.move_to_remote(branch)?;
        Left::SetAside(set_aside)
    } else {
        if let Some(made) = made {
            let head = git.head()?;
            if head != *made {
                return Err(GitError::Output {
                    command: "rebase --abort".to_owned(),
                    reason: format!(
                        "left HEAD at {}, not at the step commit {} it was at",
                        head.short(),
                        made.short()
                    ),
                });
            }
            git.uncommit_head()?;
        }
        Left::AsBefore {
            step_uncommitted: made.is_some(),
        }
    };
    Ok(Refused::Unstacked(Box::new(Unstacked {
        branch: branch.to_owned(),
        received,
        why,
        left,
        call,
    })))
}

/// Why this checkout's unpushed commits could not follow the remote's, and what it holds now.
#[derive(Debug)]
pub(crate) struct Unstacked {
    branch: String,
    received: Vec<LoggedCommit>,
    why: Unstackable,
    left: Left,
    call: &'static str,
}

#[derive(Debug)]
enum Unstackable {
    /// They change these paths where the remote's commits do too.
    Conflicted(Vec<String>),
    /// The rebase failed otherwise, such as by a hook's refusal.
    Failed(GitError),
}

/// What the checkout holds once its unpushed commits could not stack.
#[derive(Debug)]
enum Left {
    /// A local session's branch, as it was before the call, with the step commit that call made
    /// undone when it made one.
    AsBefore { step_uncommitted: bool },
    /// A run's branch, moved to the remote's, and the unpushed commits it no longer holds.
    SetAside(Vec<LoggedCommit>),
}

impl fmt::Display for Unstacked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let branch = &self.branch;
        write!(
            f,
            "`{branch}` on the remote holds {}, which this checkout lacks, and this checkout's unpushed commits ",
            Commits(&self.received)
        )?;
        match &self.why {
            Unstackable::Conflicted(paths) => write!(
                f,
                "conflict with them in {}, so nothing was pushed. ",
                paths.join(", ")
            )?,
            Unstackable::Failed(error) => write!(
                f,
                "could not be rebased onto them, so nothing was pushed:\n{error}\n"
            )?,
        }
        match &self.left {
            Left::AsBefore { step_uncommitted } => {
                if *step_uncommitted {
                    f.write_str(
                        "This step's commit was undone, so its changes are uncommitted again, and the branch",
                    )?;
                } else {
                    f.write_str("The branch")?;
                }
                write!(
                    f,
                    " is as it was before this call: bring the remote's commits in with git, as `git pull --rebase --autostash origin {branch}` does, resolve what conflicts, and call {} again",
                    self.call
                )
            }
            Left::SetAside(commits) => write!(
                f,
                "A run's agent cannot bring them together with git, so the step tools set this checkout's unpushed commits aside and moved it to the remote's `{branch}`, where the next run starts too: {}. `git show <commit>` shows what each changed: redo that work on what is there now and call finish_step, or say in a comment what conflicts and end the run",
                Commits(commits)
            ),
        }
    }
}

/// Commits as a sentence names them: each with its subject, its author and the run that made it.
pub(crate) struct Commits<'a>(pub(crate) &'a [LoggedCommit]);

impl fmt::Display for Commits<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0.len() {
            1 => f.write_str("the commit ")?,
            count => write!(f, "{count} commits, ")?,
        }
        for (at, commit) in self.0.iter().enumerate() {
            if at > 0 {
                f.write_str("; ")?;
            }
            write!(
                f,
                "{} \"{}\" by {}",
                commit.sha.short(),
                commit.subject,
                commit.author
            )?;
            if let Some(run) = &commit.run {
                write!(f, " in run {run}")?;
            }
        }
        Ok(())
    }
}
