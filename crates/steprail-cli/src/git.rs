use std::fmt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Output};
use std::time::Duration;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::output;
use steprail_multica::RepositoryIdentity;
use steprail_process::{Captured, output_within};

/// The remote Steprail reads the default branch from and pushes to.
const REMOTE: &str = "origin";
/// Where `git clone` and `git remote set-head` record the remote's default branch.
const REMOTE_HEAD: &str = "refs/remotes/origin/HEAD";
/// How long one `git` call may run, a commit's hooks and a push over a slow network included.
/// One that runs longer is taken to hang and is stopped with everything it started.
const LIMIT: Duration = Duration::from_mins(30);

/// A commit's full hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommitSha(String);

impl CommitSha {
    /// The first twelve characters, enough to tell commits of one repository apart.
    pub(crate) fn short(&self) -> &str {
        &self.0[..self.0.len().min(12)]
    }

    /// The full hash `text` holds, SHA-1 or SHA-256 in lowercase hexadecimal, as Steprail
    /// records one where git does not.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        (matches!(text.len(), 40 | 64)
            && text
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)))
        .then(|| Self(text.to_owned()))
    }
}

#[cfg(test)]
impl CommitSha {
    pub(crate) fn from_hex(hex: &str) -> Self {
        Self(hex.to_owned())
    }
}

impl fmt::Display for CommitSha {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for CommitSha {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for CommitSha {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text)
            .ok_or_else(|| de::Error::custom(format!("`{text}` is not a full commit hash")))
    }
}

/// A commit as `git log` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LoggedCommit {
    pub(crate) sha: CommitSha,
    pub(crate) subject: String,
    /// The values of its `Steprail-Issue` trailers.
    pub(crate) issues: Vec<String>,
    /// The value of its `Steprail-Plan-Revision` trailer: the id of the comment holding the plan
    /// revision a step commit was made under.
    pub(crate) plan_revision: Option<String>,
    /// The value of its `Steprail-Run` trailer: the Multica run whose step tools made it.
    pub(crate) run: Option<String>,
    /// Its author's name.
    pub(crate) author: String,
}

/// A step commit's message as `finish_step` wrote it: the title, the summary, and the trailers as
/// its last paragraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StepMessage {
    pub(crate) title: String,
    /// The paragraphs between the title and the trailers, or nothing.
    pub(crate) summary: String,
    /// The value of its `Steprail-Plan-Revision-Number` trailer.
    pub(crate) plan_revision_number: Option<u32>,
    /// The value of its `Steprail-Approved-By` trailer: `Name <user id>`, or `<user id>`.
    pub(crate) approved_by: Option<String>,
}

/// How a local branch stands to the remote's branch of the same name, as last fetched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Standing {
    /// The local branch holds every commit the remote's does.
    UpToDate,
    /// The remote's holds commits the local branch lacks, and the local branch holds none it lacks.
    Behind,
    /// Each holds commits the other lacks.
    Diverged,
}

/// What became of rebasing the commits the remote's branch lacks onto it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stacking {
    /// They follow the remote's commits now.
    Stacked,
    /// They change these paths where the remote's commits do too, so the rebase was undone and
    /// the branch is as it was.
    Conflicted(Vec<String>),
}

/// Why a `git` call gave no answer the step tools can use.
#[derive(Debug, thiserror::Error)]
pub(crate) enum GitError {
    #[error("cannot start `git`: {0}")]
    Spawn(#[source] std::io::Error),
    #[error("`git {command}` failed ({status}):\n{output}")]
    Failed {
        command: String,
        status: ExitStatus,
        output: String,
    },
    #[error("`git {command}` {reason}")]
    Output { command: String, reason: String },
    #[error("`git {command}` ran past {} minutes and was stopped", .limit.as_secs() / 60)]
    TimedOut { command: String, limit: Duration },
}

/// The repository a session works in, at the root of its checkout.
#[derive(Debug)]
pub(crate) struct Git {
    root: PathBuf,
}

impl Git {
    /// The repository `dir` is in.
    pub(crate) fn discover(dir: &Path) -> Result<Self, GitError> {
        let args = ["rev-parse", "--show-toplevel"];
        let output = call(dir, &args, None)?;
        if !output.status.success() {
            return Err(failed(&args, &output));
        }
        let root = text(&args, output)?;
        Ok(Self {
            root: PathBuf::from(root.trim_end_matches('\n')),
        })
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// Where git keeps the checkout's history and state: its git directory and, for a worktree,
    /// the repository's common directory. Neither needs to be inside the checkout; a worktree's
    /// `.git` is a file naming a directory elsewhere.
    pub(crate) fn git_dirs(&self) -> Result<Vec<PathBuf>, GitError> {
        let args = [
            "rev-parse",
            "--path-format=absolute",
            "--git-dir",
            "--git-common-dir",
        ];
        let listed = text(&args, self.success(&args)?)?;
        let mut dirs: Vec<PathBuf> = listed.lines().map(PathBuf::from).collect();
        dirs.dedup();
        Ok(dirs)
    }

    /// The branch HEAD is on, or `None` when HEAD is detached.
    pub(crate) fn current_branch(&self) -> Result<Option<String>, GitError> {
        let args = ["symbolic-ref", "--quiet", "--short", "HEAD"];
        let output = self.call(&args, None)?;
        match output.status.code() {
            Some(0) => Ok(Some(text(&args, output)?.trim_end().to_owned())),
            Some(1) => Ok(None),
            _ => Err(failed(&args, &output)),
        }
    }

    /// The commit HEAD's branch started from on the remote's `base_branch`, as last fetched: their
    /// merge base.
    pub(crate) fn base_commit(&self, base_branch: &str) -> Result<CommitSha, GitError> {
        let reference = remote_ref(base_branch);
        let args = ["merge-base", "HEAD", &reference];
        let output = self.call(&args, None)?;
        match output.status.code() {
            Some(0) => sha(&args, output),
            Some(1) => Err(GitError::Output {
                command: args.join(" "),
                reason: format!("found no commit HEAD shares with {reference}"),
            }),
            _ => Err(failed(&args, &output)),
        }
    }

    /// The file at `path` in `commit`, or `None` when the commit has none there.
    pub(crate) fn file_at(
        &self,
        commit: &CommitSha,
        path: &str,
    ) -> Result<Option<String>, GitError> {
        let listed = ["ls-tree", "--name-only", "-z", &commit.0, "--", path];
        if self.success(&listed)?.stdout.is_empty() {
            return Ok(None);
        }
        let object = format!("{commit}:{path}");
        let args = ["cat-file", "blob", &object];
        text(&args, self.success(&args)?).map(Some)
    }

    /// The repository's common git directory, which every worktree of it shares.
    pub(crate) fn common_dir(&self) -> Result<PathBuf, GitError> {
        let args = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
        let printed = text(&args, self.success(&args)?)?;
        Ok(PathBuf::from(printed.trim_end_matches('\n')))
    }

    /// Checks `commit` out, detached, in a new worktree at `path`.
    pub(crate) fn add_worktree(&self, path: &Path, commit: &CommitSha) -> Result<(), GitError> {
        let path = utf8(path)?;
        self.success(&["worktree", "add", "--quiet", "--detach", path, &commit.0])
            .map(drop)
    }

    /// Removes the worktree at `path` with what it holds.
    pub(crate) fn remove_worktree(&self, path: &Path) -> Result<(), GitError> {
        let path = utf8(path)?;
        self.success(&["worktree", "remove", "--force", path])
            .map(drop)
    }

    /// The roots of the repository's worktrees that have a working tree, as `git worktree list`
    /// lists them, the main one first. A root whose directory was removed without telling git is
    /// listed until git prunes it.
    pub(crate) fn worktrees(&self) -> Result<Vec<PathBuf>, GitError> {
        let args = ["worktree", "list", "--porcelain", "-z"];
        let listed = text(&args, self.success(&args)?)?;
        Ok(listed
            .split("\0\0")
            .filter_map(|record| {
                let fields: Vec<&str> = record.split('\0').collect();
                let root = fields
                    .iter()
                    .find_map(|field| field.strip_prefix("worktree "))?;
                (!fields.contains(&"bare")).then(|| PathBuf::from(root))
            })
            .collect())
    }

    /// This checkout's own git directory: a worktree's, not the one its worktrees share.
    pub(crate) fn git_dir(&self) -> Result<PathBuf, GitError> {
        let args = ["rev-parse", "--path-format=absolute", "--git-dir"];
        Ok(PathBuf::from(text(&args, self.success(&args)?)?.trim()))
    }

    /// The tree a commit of every change in the checkout would record, untracked files included.
    /// It is read through a copy of the index, so the checkout's own index stays as it is, and only
    /// files that changed since git last looked at them are read again.
    pub(crate) fn tree_of_changes(&self) -> Result<String, GitError> {
        let index = self.index_copy()?;
        self.success_in(index.path(), &["add", "--all"])?;
        let args = ["write-tree"];
        Ok(text(&args, self.success_in(index.path(), &args)?)?
            .trim()
            .to_owned())
    }

    /// A copy of this checkout's index, or of HEAD's tree when the checkout has none yet, which
    /// git can refresh or change without taking the checkout's index lock. The copy keeps the
    /// index's modification time: git compares by content an entry no older than its index file,
    /// since a file rewritten at the same size within the same clock tick looks unchanged by its
    /// stat, and a copy as new as the moment it was made would let those entries be trusted. The
    /// time is read before the copy, so an index rewritten meanwhile errs towards comparing.
    fn index_copy(&self) -> Result<IndexCopy, GitError> {
        let dir = tempfile::tempdir().map_err(GitError::Spawn)?;
        let copy = IndexCopy {
            path: dir.path().join("index"),
            _dir: dir,
        };
        let own = self.git_dir()?.join("index");
        if own.exists() {
            let modified = std::fs::metadata(&own)
                .and_then(|metadata| metadata.modified())
                .map_err(GitError::Spawn)?;
            std::fs::read(&own)
                .and_then(|content| std::fs::write(copy.path(), content))
                .map_err(GitError::Spawn)?;
            std::fs::File::options()
                .write(true)
                .open(copy.path())
                .and_then(|file| file.set_modified(modified))
                .map_err(GitError::Spawn)?;
        } else {
            self.success_in(copy.path(), &["read-tree", "HEAD"])?;
        }
        Ok(copy)
    }

    /// Whether the working tree differs from HEAD, untracked files included.
    pub(crate) fn has_changes(&self) -> Result<bool, GitError> {
        let args = ["status", "--porcelain=v1", "-z", "--untracked-files=all"];
        Ok(!self.success(&args)?.stdout.is_empty())
    }

    /// The commits HEAD has that `base` does not, newest first.
    pub(crate) fn commits_since(&self, base: &CommitSha) -> Result<Vec<LoggedCommit>, GitError> {
        self.logged(&format!("{base}..HEAD"))
    }

    /// The commits the remote's `branch`, as last fetched, has that HEAD does not, newest first.
    pub(crate) fn lacked_commits(&self, branch: &str) -> Result<Vec<LoggedCommit>, GitError> {
        self.logged(&format!("HEAD..{}", remote_ref(branch)))
    }

    /// The commits HEAD has that the remote's `branch`, as last fetched, does not, newest first.
    pub(crate) fn unpushed_commits(&self, branch: &str) -> Result<Vec<LoggedCommit>, GitError> {
        self.logged(&format!("{}..HEAD", remote_ref(branch)))
    }

    /// The commits `range` names, newest first.
    fn logged(&self, range: &str) -> Result<Vec<LoggedCommit>, GitError> {
        // Records end with NUL, which no commit message holds; the subject comes last, so
        // whatever it holds stays in it.
        let format = "--format=%H%x1f%(trailers:key=Steprail-Issue,valueonly,separator=%x1d)%x1f%(trailers:key=Steprail-Plan-Revision,valueonly,separator=%x1d)%x1f%(trailers:key=Steprail-Run,valueonly,separator=%x1d)%x1f%an%x1f%s";
        let args = ["log", "-z", format, range];
        let listing = text(&args, self.success(&args)?)?;
        listing
            .split('\0')
            .filter(|record| !record.is_empty())
            .map(|record| {
                let fields: Vec<&str> = record.splitn(6, '\x1f').collect();
                let [sha, issues, plan_revisions, runs, author, subject] = fields.as_slice() else {
                    return Err(GitError::Output {
                        command: args.join(" "),
                        reason: format!("printed a record without its six fields: {record:?}"),
                    });
                };
                let values = |listed: &str| -> Vec<String> {
                    listed
                        .split('\x1d')
                        .map(str::trim)
                        .filter(|value| !value.is_empty())
                        .map(str::to_owned)
                        .collect()
                };
                Ok(LoggedCommit {
                    sha: CommitSha((*sha).to_owned()),
                    subject: (*subject).to_owned(),
                    issues: values(issues),
                    plan_revision: values(plan_revisions).into_iter().next(),
                    run: values(runs).into_iter().next(),
                    author: (*author).to_owned(),
                })
            })
            .collect()
    }

    /// Stages every change and commits it with `message` and then `trailers` as the message's last
    /// paragraph, through the repository's hooks. The trailers are written into the message rather
    /// than through `--trailer`, so the repository's `trailer.*` settings cannot drop or merge
    /// them, and lines at the end of `message` that look like trailers stay in the body. When no
    /// commit is made, whether a hook refused it or the call failed or ran past its limit, the
    /// index is put back as it was, so what a person staged stays staged and nothing else is.
    pub(crate) fn commit_all(
        &self,
        message: &str,
        trailers: &[String],
    ) -> Result<CommitSha, GitError> {
        self.commit_all_within(message, trailers, LIMIT)
    }

    /// [`Self::commit_all`], with the commit's own call bounded by `limit`. A call stopped after
    /// HEAD moved, in a `post-commit` hook, made the commit, so the commit is what it answers.
    fn commit_all_within(
        &self,
        message: &str,
        trailers: &[String],
        limit: Duration,
    ) -> Result<CommitSha, GitError> {
        let before = self.head()?;
        let staged = text(&["write-tree"], self.success(&["write-tree"])?)?
            .trim()
            .to_owned();
        let message = format!("{}\n\n{}\n", message.trim_end(), trailers.join("\n"));
        let args = ["commit", "--file=-"];
        let committed = self.success(&["add", "--all"]).and_then(|_| {
            let output = call_within(&self.root, &args, Some(&message), None, limit)?;
            if output.status.success() {
                Ok(())
            } else {
                Err(failed(&args, &output))
            }
        });
        let head = self.head()?;
        match committed {
            Ok(()) => Ok(head),
            Err(_) if head != before => Ok(head),
            Err(error) => {
                self.success(&["read-tree", &staged])?;
                Err(error)
            }
        }
    }

    /// The remote's default branch as the last fetch recorded it, such as `main`: the fetched
    /// branch `origin/HEAD` points to. `None` when `origin/HEAD` is missing, is a plain ref rather
    /// than a pointer, as in some checkouts a daemon prepares, or points to a branch no longer
    /// fetched.
    pub(crate) fn fetched_default_branch(&self) -> Result<Option<String>, GitError> {
        let args = ["symbolic-ref", "--quiet", REMOTE_HEAD];
        let output = self.call(&args, None)?;
        match output.status.code() {
            Some(0) => {}
            Some(1) => return Ok(None),
            _ => return Err(failed(&args, &output)),
        }
        let printed = text(&args, output)?;
        let target = printed.trim();
        let Some(branch) = target
            .strip_prefix(&remote_ref(""))
            .filter(|branch| !branch.is_empty())
        else {
            return Err(GitError::Output {
                command: args.join(" "),
                reason: format!("printed {target:?}, which is not a branch of {REMOTE}"),
            });
        };
        Ok(self.has_fetched_branch(branch)?.then(|| branch.to_owned()))
    }

    /// The value this clone's own configuration gives `key`, or `None` when it gives none.
    pub(crate) fn local_config(&self, key: &str) -> Result<Option<String>, GitError> {
        let args = ["config", "--local", "--get", key];
        let output = self.call(&args, None)?;
        match output.status.code() {
            Some(0) => Ok(Some(text(&args, output)?.trim_end().to_owned())),
            Some(1) => Ok(None),
            _ => Err(failed(&args, &output)),
        }
    }

    /// Sets `key` to `value` in this clone's own configuration.
    pub(crate) fn set_local_config(&self, key: &str, value: &str) -> Result<(), GitError> {
        self.success(&["config", "--local", key, value]).map(drop)
    }

    /// The repository the remote is, as Multica tells repositories apart, from its URL with git's
    /// `insteadOf` rewrites applied.
    pub(crate) fn repository(&self) -> Result<RepositoryIdentity, GitError> {
        let args = ["remote", "get-url", REMOTE];
        Ok(RepositoryIdentity::of_url(&text(
            &args,
            self.success(&args)?,
        )?))
    }

    /// The remote's default branch as the remote names it now, or `None` when it names none, as an
    /// empty repository does.
    pub(crate) fn remote_default_branch(&self) -> Result<Option<String>, GitError> {
        let args = ["ls-remote", "--symref", REMOTE, "HEAD"];
        let listed = text(&args, self.success(&args)?)?;
        Ok(listed
            .lines()
            .find_map(|line| {
                line.strip_prefix("ref: refs/heads/")?
                    .strip_suffix("\tHEAD")
            })
            .map(str::to_owned))
    }

    /// The commit the remote's `branch` is at, as last fetched.
    pub(crate) fn fetched_head(&self, branch: &str) -> Result<CommitSha, GitError> {
        let reference = format!("{}^{{commit}}", remote_ref(branch));
        let args = ["rev-parse", "--verify", reference.as_str()];
        sha(&args, self.success(&args)?)
    }

    /// The commit HEAD is at.
    pub(crate) fn head(&self) -> Result<CommitSha, GitError> {
        let args = ["rev-parse", "HEAD"];
        sha(&args, self.success(&args)?)
    }

    /// Pushes HEAD to the remote's `branch`. A checkout whose own branch is named `branch`, as a
    /// person's is, tracks the remote's; a run's branch is the daemon's own and tracks nothing.
    pub(crate) fn push(&self, branch: &str) -> Result<(), GitError> {
        let target = format!("HEAD:refs/heads/{branch}");
        if self.current_branch()?.as_deref() == Some(branch) {
            self.success(&["push", "--set-upstream", REMOTE, &target])
        } else {
            self.success(&["push", REMOTE, &target])
        }
        .map(drop)
    }

    /// Whether the remote's `branch`, as the last push or fetch recorded it, holds every commit of
    /// HEAD.
    pub(crate) fn is_pushed(&self, branch: &str) -> Result<bool, GitError> {
        Ok(self.has_fetched_branch(branch)? && self.is_ancestor("HEAD", &remote_ref(branch))?)
    }

    /// Whether HEAD holds a commit no remote-tracking ref holds: work this checkout alone has.
    pub(crate) fn holds_unpushed_work(&self) -> Result<bool, GitError> {
        let args = ["rev-list", "--count", "HEAD", "--not", "--remotes"];
        Ok(text(&args, self.success(&args)?)?.trim() != "0")
    }

    /// Moves the current branch to the remote's `branch`, as last fetched, carrying uncommitted
    /// changes; git refuses when one is in a file that differs between the two.
    pub(crate) fn catch_up_to_remote(&self, branch: &str) -> Result<(), GitError> {
        self.success(&["reset", "--quiet", "--keep", &remote_ref(branch)])
            .map(drop)
    }

    /// The message of the step commit `commit`. Git reads trailers from a message's last
    /// paragraph, and `commit_all` writes the step tools' there, so what comes between the title
    /// and that paragraph is the summary.
    pub(crate) fn step_message(&self, commit: &CommitSha) -> Result<StepMessage, GitError> {
        let format = "--format=%(trailers:key=Steprail-Plan-Revision-Number,valueonly,separator=%x1d)%x1f%(trailers:key=Steprail-Approved-By,valueonly,separator=%x1d)%x1f%B";
        let args = ["log", "-1", format, &commit.0];
        let printed = text(&args, self.success(&args)?)?;
        let malformed = |reason: String| GitError::Output {
            command: args.join(" "),
            reason,
        };
        let fields: Vec<&str> = printed.splitn(3, '\x1f').collect();
        let [numbers, approvers, message] = fields.as_slice() else {
            return Err(malformed(format!(
                "printed a record without its three fields: {printed:?}"
            )));
        };
        let first = |listed: &str| {
            listed
                .split('\x1d')
                .map(str::trim)
                .find(|value| !value.is_empty())
                .map(str::to_owned)
        };
        let plan_revision_number = first(numbers)
            .map(|number| {
                number.parse().map_err(|_| {
                    malformed(format!(
                        "named plan revision number {number:?}, which is not a number"
                    ))
                })
            })
            .transpose()?;
        let Some((head, _trailers)) = message.trim_end().rsplit_once("\n\n") else {
            return Err(malformed(format!(
                "printed a message without a paragraph of trailers: {message:?}"
            )));
        };
        let (title, summary) = head.split_once("\n\n").unwrap_or((head, ""));
        Ok(StepMessage {
            title: title.to_owned(),
            summary: summary.to_owned(),
            plan_revision_number,
            approved_by: first(approvers),
        })
    }

    /// Whether the repository has a local `branch`.
    pub(crate) fn has_local_branch(&self, branch: &str) -> Result<bool, GitError> {
        self.has_ref(&format!("refs/heads/{branch}"))
    }

    /// Whether the repository has the tag `name`.
    pub(crate) fn has_tag(&self, name: &str) -> Result<bool, GitError> {
        self.has_ref(&format!("refs/tags/{name}"))
    }

    fn has_ref(&self, reference: &str) -> Result<bool, GitError> {
        let args = ["show-ref", "--verify", "--quiet", reference];
        let output = self.call(&args, None)?;
        match output.status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(failed(&args, &output)),
        }
    }

    /// Whether the remote has `branch`, asking the remote rather than the last fetch.
    pub(crate) fn has_remote_branch(&self, branch: &str) -> Result<bool, GitError> {
        let reference = format!("refs/heads/{branch}");
        let args = ["ls-remote", "--exit-code", "--heads", REMOTE, &reference];
        let output = self.call(&args, None)?;
        match output.status.code() {
            Some(0) => Ok(true),
            Some(2) => Ok(false),
            _ => Err(failed(&args, &output)),
        }
    }

    /// Whether the last fetch saw `branch` on the remote.
    pub(crate) fn has_fetched_branch(&self, branch: &str) -> Result<bool, GitError> {
        let reference = format!("refs/remotes/{REMOTE}/{branch}^{{commit}}");
        let args = ["rev-parse", "--verify", "--quiet", &reference];
        let output = self.call(&args, None)?;
        match output.status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(failed(&args, &output)),
        }
    }

    /// Moves HEAD to the local `branch`, carrying uncommitted changes as `git switch` does.
    pub(crate) fn switch(&self, branch: &str) -> Result<(), GitError> {
        self.success(&["switch", branch]).map(drop)
    }

    /// Creates `branch` at HEAD and moves to it.
    pub(crate) fn switch_new(&self, branch: &str) -> Result<(), GitError> {
        self.success(&["switch", "--create", branch]).map(drop)
    }

    /// Fetches the remote's `branch` into its remote-tracking ref.
    pub(crate) fn fetch_branch(&self, branch: &str) -> Result<(), GitError> {
        let refspec = format!("+refs/heads/{branch}:{}", remote_ref(branch));
        self.success(&["fetch", "--quiet", REMOTE, &refspec])
            .map(drop)
    }

    /// Creates a local `branch` that tracks the remote's, as last fetched, and moves to it.
    pub(crate) fn switch_tracking(&self, branch: &str) -> Result<(), GitError> {
        let upstream = format!("{REMOTE}/{branch}");
        self.success(&["switch", "--create", branch, "--track", &upstream])
            .map(drop)
    }

    /// How the local `branch` stands to the remote's, as last fetched.
    pub(crate) fn standing(&self, branch: &str) -> Result<Standing, GitError> {
        let local = format!("refs/heads/{branch}");
        let remote = remote_ref(branch);
        if self.is_ancestor(&remote, &local)? {
            Ok(Standing::UpToDate)
        } else if self.is_ancestor(&local, &remote)? {
            Ok(Standing::Behind)
        } else {
            Ok(Standing::Diverged)
        }
    }

    /// Moves the current branch forward to the remote's `branch`, as last fetched, carrying
    /// uncommitted changes; git refuses when they would be overwritten.
    pub(crate) fn fast_forward(&self, branch: &str) -> Result<(), GitError> {
        self.success(&["merge", "--quiet", "--ff-only", &remote_ref(branch)])
            .map(drop)
    }

    /// Rebases the current branch's commits that the remote's `branch`, as last fetched, lacks onto
    /// it, through the repository's hooks, keeping merges and commits that become empty. A rebase
    /// that stops, on a conflict or otherwise, is undone, so the branch is as it was unless it
    /// stacked.
    pub(crate) fn stack_on_remote(&self, branch: &str) -> Result<Stacking, GitError> {
        let onto = remote_ref(branch);
        let args = [
            "rebase",
            "--quiet",
            "--rebase-merges",
            "--empty=keep",
            "--no-autostash",
            onto.as_str(),
        ];
        let output = self.call(&args, None)?;
        if output.status.success() {
            return Ok(Stacking::Stacked);
        }
        let conflicted =
            listed_paths(&self.success(&["diff", "--name-only", "--diff-filter=U", "-z"])?);
        if self.is_rebasing()? {
            self.success(&["rebase", "--abort"])?;
        }
        if conflicted.is_empty() {
            Err(failed(&args, &output))
        } else {
            Ok(Stacking::Conflicted(conflicted))
        }
    }

    /// Whether a rebase stopped in this checkout and waits to go on or be undone.
    fn is_rebasing(&self) -> Result<bool, GitError> {
        for state in ["rebase-merge", "rebase-apply"] {
            let args = ["rev-parse", "--path-format=absolute", "--git-path", state];
            if Path::new(text(&args, self.success(&args)?)?.trim()).exists() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Moves the current branch back to HEAD's first parent, leaving what HEAD changed in the
    /// working tree, uncommitted and unstaged.
    pub(crate) fn uncommit_head(&self) -> Result<(), GitError> {
        self.success(&["reset", "--quiet", "HEAD^"]).map(drop)
    }

    /// Moves the current branch and the working tree to the remote's `branch`, as last fetched.
    /// Uncommitted changes to tracked files are lost; untracked and ignored files stay.
    pub(crate) fn move_to_remote(&self, branch: &str) -> Result<(), GitError> {
        self.success(&["reset", "--quiet", "--hard", &remote_ref(branch)])
            .map(drop)
    }

    /// Of `branches`, those the remote has, asking the remote rather than the last fetch.
    pub(crate) fn remote_branches(&self, branches: &[&str]) -> Result<Vec<String>, GitError> {
        if branches.is_empty() {
            return Ok(Vec::new());
        }
        let references: Vec<String> = branches
            .iter()
            .map(|branch| format!("refs/heads/{branch}"))
            .collect();
        let mut args = vec!["ls-remote", "--heads", REMOTE];
        args.extend(references.iter().map(String::as_str));
        let listed = text(&args, self.success(&args)?)?;
        // A pattern also matches a longer name ending in it, so only an exact name counts.
        Ok(listed
            .lines()
            .filter_map(|line| line.split_once('\t'))
            .filter_map(|(_, reference)| reference.strip_prefix("refs/heads/"))
            .filter(|branch| branches.contains(branch))
            .map(str::to_owned)
            .collect())
    }

    /// Fetches the remote's `branches` into their remote-tracking refs, in one fetch.
    pub(crate) fn fetch_branches(&self, branches: &[&str]) -> Result<(), GitError> {
        let refspecs: Vec<String> = branches
            .iter()
            .map(|branch| format!("+refs/heads/{branch}:{}", remote_ref(branch)))
            .collect();
        let mut args = vec!["fetch", "--quiet", REMOTE];
        args.extend(refspecs.iter().map(String::as_str));
        self.success(&args).map(drop)
    }

    /// The paths the remote's `branch`, as last fetched, changed since it left the remote's
    /// `base_branch`. A renamed file counts at both of its paths.
    pub(crate) fn changed_on(
        &self,
        branch: &str,
        base_branch: &str,
    ) -> Result<Vec<String>, GitError> {
        let range = format!("{}...{}", remote_ref(base_branch), remote_ref(branch));
        Ok(listed_paths(&self.success(&[
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            &range,
        ])?))
    }

    /// The paths this checkout changed since `base`: in commits, in uncommitted changes, and in
    /// files git does not track yet. A renamed file counts at both of its paths. It is read through
    /// a copy of the index: comparing the files with `base` refreshes what the index knows of them,
    /// which in the checkout's own index would take its lock and fail a commit made there meanwhile.
    pub(crate) fn changed_since(&self, base: &CommitSha) -> Result<Vec<String>, GitError> {
        let index = self.index_copy()?;
        let mut paths = listed_paths(&self.success_in(
            index.path(),
            &["diff", "--name-only", "--no-renames", "-z", &base.0],
        )?);
        paths.extend(listed_paths(&self.success_in(
            index.path(),
            &["ls-files", "--others", "--exclude-standard", "-z"],
        )?));
        paths.sort_unstable();
        paths.dedup();
        Ok(paths)
    }

    fn is_ancestor(&self, ancestor: &str, descendant: &str) -> Result<bool, GitError> {
        let args = ["merge-base", "--is-ancestor", ancestor, descendant];
        let output = self.call(&args, None)?;
        match output.status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(failed(&args, &output)),
        }
    }

    fn call(&self, args: &[&str], input: Option<&str>) -> Result<Output, GitError> {
        call(&self.root, args, input)
    }

    fn success(&self, args: &[&str]) -> Result<Output, GitError> {
        let output = self.call(args, None)?;
        if output.status.success() {
            Ok(output)
        } else {
            Err(failed(args, &output))
        }
    }

    /// Runs `git` with `index` as its index in place of the checkout's.
    fn success_in(&self, index: &Path, args: &[&str]) -> Result<Output, GitError> {
        let output = call_within(&self.root, args, None, Some(index), LIMIT)?;
        if output.status.success() {
            Ok(output)
        } else {
            Err(failed(args, &output))
        }
    }
}

/// A copy of a checkout's index in a folder of its own, removed when dropped.
struct IndexCopy {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

impl IndexCopy {
    fn path(&self) -> &Path {
        &self.path
    }
}

/// The paths a command printed, each ended by NUL.
fn listed_paths(output: &Output) -> Vec<String> {
    output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| String::from_utf8_lossy(path).into_owned())
        .collect()
}

/// Where a fetch of the remote's `branch` is kept.
fn remote_ref(branch: &str) -> String {
    format!("refs/remotes/{REMOTE}/{branch}")
}

/// Runs `git` in `dir` within [`LIMIT`], as [`call_within`] does.
fn call(dir: &Path, args: &[&str], input: Option<&str>) -> Result<Output, GitError> {
    call_within(dir, args, input, None, LIMIT)
}

/// Runs `git` in `dir`, stopping it and everything it started once it runs past `limit`. Its
/// stdin is `input` or nothing, and its output is captured: the step tools speak MCP on their own
/// stdin and stdout. It uses `index` in place of the checkout's index when given. It never prompts
/// for credentials, which would wait on a terminal nobody watches, and takes no optional lock, such
/// as the index lock `git status` takes to refresh the index, which would fail a commit made in the
/// checkout at that moment; a command whose own work needs a lock still takes it.
fn call_within(
    dir: &Path,
    args: &[&str],
    input: Option<&str>,
    index: Option<&Path>,
    limit: Duration,
) -> Result<Output, GitError> {
    let mut command = Command::new("git");
    command
        .args(args)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_OPTIONAL_LOCKS", "0");
    if let Some(index) = index {
        command.env("GIT_INDEX_FILE", index);
    }
    match output_within(&mut command, input.map(str::as_bytes), limit).map_err(GitError::Spawn)? {
        Captured::TimedOut => Err(GitError::TimedOut {
            command: args.join(" "),
            limit,
        }),
        Captured::Exited(output) => Ok(output),
    }
}

fn utf8(path: &Path) -> Result<&str, GitError> {
    path.to_str().ok_or_else(|| GitError::Output {
        command: "worktree".to_owned(),
        reason: format!("cannot name {}, which is not UTF-8", path.display()),
    })
}

fn failed(args: &[&str], output: &Output) -> GitError {
    let mut both = output.stdout.clone();
    both.extend_from_slice(&output.stderr);
    GitError::Failed {
        command: args.join(" "),
        status: output.status,
        output: output::tail(&both).trim_end().to_owned(),
    }
}

fn text(args: &[&str], output: Output) -> Result<String, GitError> {
    String::from_utf8(output.stdout).map_err(|_| GitError::Output {
        command: args.join(" "),
        reason: "printed what is not UTF-8".to_owned(),
    })
}

fn sha(args: &[&str], output: Output) -> Result<CommitSha, GitError> {
    let printed = text(args, output)?;
    let sha = printed.trim();
    if sha.is_empty() || !sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(GitError::Output {
            command: args.join(" "),
            reason: format!("printed {printed:?}, which is not a commit hash"),
        });
    }
    Ok(CommitSha(sha.to_owned()))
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
    fn a_worktree_names_its_own_git_directory_and_the_common_one() {
        let root = tempfile::tempdir().unwrap();
        let main = root.path().join("main");
        std::fs::create_dir(&main).unwrap();
        git(&main, &["init", "--quiet", "--initial-branch=main"]);
        git(
            &main,
            &[
                "-c",
                "user.name=Someone",
                "-c",
                "user.email=someone@example.com",
                "commit",
                "--quiet",
                "--allow-empty",
                "--message",
                "start",
            ],
        );
        let common = main.join(".git").canonicalize().unwrap();
        assert_eq!(
            Git::discover(&main).unwrap().git_dirs().unwrap(),
            std::slice::from_ref(&common)
        );

        git(
            &main,
            &["worktree", "add", "--quiet", "-b", "work", "../work"],
        );
        let dirs = Git::discover(&root.path().join("work"))
            .unwrap()
            .git_dirs()
            .unwrap();
        assert_eq!(dirs, [common.join("worktrees/work"), common]);
    }

    #[test]
    fn a_bare_clone_lists_only_the_worktrees_that_have_a_working_tree() {
        let root = tempfile::tempdir().unwrap();
        git(
            root.path(),
            &[
                "init",
                "--quiet",
                "--bare",
                "--initial-branch=main",
                "bare.git",
            ],
        );
        git(
            &root.path().join("bare.git"),
            &[
                "worktree", "add", "--quiet", "--orphan", "-b", "work", "../work",
            ],
        );
        let roots = Git::discover(&root.path().join("work"))
            .unwrap()
            .worktrees()
            .unwrap();
        assert_eq!(roots, [root.path().join("work").canonicalize().unwrap()]);
    }

    #[test]
    fn the_commits_since_a_base_keep_their_subject_whole_and_their_trailers() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        git(dir, &["init", "--quiet", "--initial-branch=main"]);
        let commit = |message: &str| {
            git(
                dir,
                &[
                    "-c",
                    "user.name=Someone",
                    "-c",
                    "user.email=someone@example.com",
                    "commit",
                    "--quiet",
                    "--allow-empty",
                    "--message",
                    message,
                ],
            );
        };
        commit("start");
        let repository = Git::discover(dir).unwrap();
        let base = repository.head().unwrap();
        commit("Add the form\n\nSteprail-Issue: issue-9\nSteprail-Plan-Revision: comment-1");
        commit("odd \u{1f} subject | with a pipe");
        let logged = repository.commits_since(&base).unwrap();
        let read: Vec<(&str, &[String], Option<&str>)> = logged
            .iter()
            .map(|commit| {
                (
                    commit.subject.as_str(),
                    commit.issues.as_slice(),
                    commit.plan_revision.as_deref(),
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                ("odd \u{1f} subject | with a pipe", &[][..], None),
                (
                    "Add the form",
                    &["issue-9".to_owned()][..],
                    Some("comment-1")
                ),
            ]
        );
    }

    #[test]
    fn a_renamed_file_counts_as_changed_at_both_of_its_paths() {
        let root = tempfile::tempdir().unwrap();
        let commit = |message: &str| {
            git(
                root.path(),
                &[
                    "-c",
                    "user.name=Someone",
                    "-c",
                    "user.email=someone@example.com",
                    "commit",
                    "--quiet",
                    "--message",
                    message,
                ],
            );
        };
        git(root.path(), &["init", "--quiet", "--initial-branch=main"]);
        git(root.path(), &["config", "diff.renames", "true"]);
        std::fs::write(root.path().join("old.txt"), "the same lines\n".repeat(20)).unwrap();
        git(root.path(), &["add", "old.txt"]);
        commit("start");
        let repository = Git::discover(root.path()).unwrap();
        let start = repository.head().unwrap();
        git(root.path(), &["mv", "old.txt", "new.txt"]);
        commit("rename");

        assert_eq!(
            repository.changed_since(&start).unwrap(),
            ["new.txt".to_owned(), "old.txt".to_owned()]
        );
    }

    #[test]
    fn a_refused_commit_leaves_the_index_as_it_was() {
        let root = tempfile::tempdir().unwrap();
        git(root.path(), &["init", "--quiet", "--initial-branch=main"]);
        git(root.path(), &["config", "user.name", "Someone"]);
        git(
            root.path(),
            &["config", "user.email", "someone@example.com"],
        );
        std::fs::write(root.path().join("a.txt"), "one\n").unwrap();
        git(root.path(), &["add", "a.txt"]);
        git(root.path(), &["commit", "--quiet", "--message", "start"]);
        std::fs::write(root.path().join("a.txt"), "two\n").unwrap();
        git(root.path(), &["add", "a.txt"]);
        std::fs::write(root.path().join("a.txt"), "three\n").unwrap();
        std::fs::write(root.path().join("b.txt"), "scratch\n").unwrap();
        let hook = root.path().join(".git/hooks/pre-commit");
        std::fs::write(&hook, "#!/bin/sh\necho refused >&2\nexit 1\n").unwrap();
        std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();

        let repository = Git::discover(root.path()).unwrap();
        assert!(matches!(
            repository.commit_all("Add b", &[]),
            Err(GitError::Failed { output, .. }) if output.contains("refused")
        ));
        let staged = |args: &[&str]| {
            String::from_utf8(
                Command::new("git")
                    .args(args)
                    .current_dir(root.path())
                    .output()
                    .unwrap()
                    .stdout,
            )
            .unwrap()
        };
        assert_eq!(staged(&["diff", "--cached", "--name-only"]), "a.txt\n");
        assert_eq!(staged(&["show", ":a.txt"]), "two\n");
    }

    #[test]
    fn a_commit_stopped_before_it_is_made_leaves_the_index_as_it_was_and_one_stopped_after_stands()
    {
        let root = tempfile::tempdir().unwrap();
        git(root.path(), &["init", "--quiet", "--initial-branch=main"]);
        git(root.path(), &["config", "user.name", "Someone"]);
        git(
            root.path(),
            &["config", "user.email", "someone@example.com"],
        );
        std::fs::write(root.path().join("a.txt"), "one\n").unwrap();
        git(root.path(), &["add", "a.txt"]);
        git(root.path(), &["commit", "--quiet", "--message", "start"]);
        std::fs::write(root.path().join("b.txt"), "scratch\n").unwrap();
        let hook = |name: &str| {
            let hook = root.path().join(".git/hooks").join(name);
            std::fs::write(&hook, "#!/bin/sh\nsleep 30\n").unwrap();
            std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755))
                .unwrap();
            hook
        };
        let repository = Git::discover(root.path()).unwrap();
        let before = repository.head().unwrap();
        let waiting = hook("pre-commit");
        assert!(matches!(
            repository.commit_all_within("Add b", &[], Duration::from_millis(500)),
            Err(GitError::TimedOut { .. })
        ));
        assert_eq!(repository.head().unwrap(), before);
        assert_eq!(
            git_output(root.path(), &["diff", "--cached", "--name-only"]),
            ""
        );

        std::fs::remove_file(waiting).unwrap();
        hook("post-commit");
        let committed = repository
            .commit_all_within("Add b", &[], Duration::from_millis(500))
            .unwrap();
        assert_ne!(committed, before);
        assert_eq!(repository.head().unwrap(), committed);
    }

    #[test]
    fn a_copy_of_the_index_keeps_the_time_git_tells_racy_entries_by() {
        let root = tempfile::tempdir().unwrap();
        git(root.path(), &["init", "--quiet", "--initial-branch=main"]);
        std::fs::write(root.path().join("a.txt"), "one\n").unwrap();
        git(root.path(), &["add", "a.txt"]);
        let index = root.path().join(".git/index");
        let then = std::time::SystemTime::UNIX_EPOCH + Duration::from_hours(24);
        std::fs::File::options()
            .write(true)
            .open(&index)
            .unwrap()
            .set_modified(then)
            .unwrap();

        let copy = Git::discover(root.path()).unwrap().index_copy().unwrap();
        let copied = std::fs::metadata(copy.path()).unwrap();
        assert_eq!(copied.modified().unwrap(), then);
        assert_eq!(
            std::fs::read(copy.path()).unwrap(),
            std::fs::read(&index).unwrap()
        );
    }

    #[test]
    fn reading_a_checkout_leaves_its_index_as_it_was() {
        let root = tempfile::tempdir().unwrap();
        git(root.path(), &["init", "--quiet", "--initial-branch=main"]);
        git(root.path(), &["config", "user.name", "Someone"]);
        git(
            root.path(),
            &["config", "user.email", "someone@example.com"],
        );
        std::fs::write(root.path().join("a.txt"), "one\n").unwrap();
        std::fs::write(root.path().join("b.txt"), "one\n").unwrap();
        git(root.path(), &["add", "a.txt", "b.txt"]);
        git(root.path(), &["commit", "--quiet", "--message", "start"]);
        std::fs::write(root.path().join("b.txt"), "two\n").unwrap();
        std::fs::write(root.path().join("c.txt"), "new\n").unwrap();
        // a.txt holds what was committed but no longer looks as the index saw it, which a read
        // that refreshes the index writes there.
        std::fs::File::options()
            .write(true)
            .open(root.path().join("a.txt"))
            .unwrap()
            .set_modified(std::time::SystemTime::UNIX_EPOCH + Duration::from_hours(24))
            .unwrap();
        let index = root.path().join(".git/index");
        let before = std::fs::read(&index).unwrap();
        let repository = Git::discover(root.path()).unwrap();
        let base = repository.head().unwrap();

        assert_eq!(repository.changed_since(&base).unwrap(), ["b.txt", "c.txt"]);
        assert_eq!(std::fs::read(&index).unwrap(), before, "changed_since");
        assert!(repository.has_changes().unwrap());
        assert_eq!(std::fs::read(&index).unwrap(), before, "has_changes");
    }

    fn git_output(dir: &Path, args: &[&str]) -> String {
        String::from_utf8(
            Command::new("git")
                .args(args)
                .current_dir(dir)
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap()
    }

    #[test]
    fn a_git_call_past_its_limit_is_stopped() {
        let root = tempfile::tempdir().unwrap();
        git(root.path(), &["init", "--quiet"]);
        let started = std::time::Instant::now();
        assert!(matches!(
            call_within(
                root.path(),
                &["-c", "alias.wait=!sleep 30", "wait"],
                None,
                None,
                Duration::from_millis(500),
            ),
            Err(GitError::TimedOut { .. })
        ));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_folder_outside_any_repository_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(
            Git::discover(dir.path()),
            Err(GitError::Failed { .. })
        ));
    }
}
