//! The issue's branch, where an issue's step commits go in a local session and in a Multica run
//! alike, so that either picks up what the other pushed. An issue records it in its metadata, with
//! the repository it is in, when a session or a run first links to it, and every reader reads it
//! there: a local session finds its issue by the branch it is on in its repository, and the work in
//! flight reads what other issues' branches changed.

use std::collections::BTreeSet;

use steprail_multica::{
    Issue, IssueId, IssueKey, MetadataValue, Multica, MulticaError, RepositoryIdentity,
    StatusCatalog, StatusKey,
};

use crate::git::{Git, GitError, Standing};

/// The metadata key an issue records its branch under.
const BRANCH_KEY: &str = "steprail.branch";
/// The metadata key an issue records its branch's repository under.
const REPOSITORY_KEY: &str = "steprail.repository";

/// The branch Steprail names for the issue `key` when the session names none.
pub(crate) fn default_name(key: &IssueKey) -> String {
    format!("steprail/{key}")
}

/// The branch `issue` records, or `None` when it records none yet.
pub(crate) fn recorded(issue: &Issue) -> Result<Option<&str>, BranchError> {
    recorded_text(issue, BRANCH_KEY)
}

/// The repository `issue` records its branch in, or `None` when it records none, as an issue linked
/// before repositories were recorded does.
pub(crate) fn recorded_repository(
    issue: &Issue,
) -> Result<Option<RepositoryIdentity>, BranchError> {
    Ok(recorded_text(issue, REPOSITORY_KEY)?.map(RepositoryIdentity::recorded))
}

fn recorded_text<'a>(
    issue: &'a Issue,
    metadata: &'static str,
) -> Result<Option<&'a str>, BranchError> {
    match issue.metadata.get(metadata) {
        None => Ok(None),
        Some(MetadataValue::String(text)) if !text.is_empty() => Ok(Some(text)),
        Some(_) => Err(BranchError::Unreadable {
            key: issue.key.clone(),
            metadata,
        }),
    }
}

/// The issues in one of `statuses` that record their branch in `repository`, in any project.
pub(crate) fn recording(
    multica: &Multica,
    repository: &RepositoryIdentity,
    statuses: &[StatusKey],
) -> Result<Vec<Issue>, MulticaError> {
    multica.issues_with_metadata(REPOSITORY_KEY, repository.as_str(), statuses)
}

/// Whether `issue`'s branch may be in `repository`: it records `repository`, or no repository or
/// one that cannot be read, so that its branch could be there.
fn may_be_in(issue: &Issue, repository: &RepositoryIdentity) -> bool {
    !matches!(recorded_repository(issue), Ok(Some(recorded)) if recorded != *repository)
}

/// Refuses to work on `issue` in a checkout of `repository` when it records its branch in another.
pub(crate) fn in_repository(
    issue: &Issue,
    repository: &RepositoryIdentity,
) -> Result<(), BranchError> {
    match recorded_repository(issue)? {
        Some(recorded) if recorded != *repository => Err(BranchError::OtherRepository {
            key: issue.key.clone(),
            recorded,
            here: repository.clone(),
        }),
        _ => Ok(()),
    }
}

/// Records on `issue` what it lacks of `branch` and `repository`: both when it records no branch
/// yet, and the repository alone when it was linked before repositories were recorded. The
/// repository goes first, so an issue seen recording a branch records its repository too.
///
/// A branch recorded now is read again among the unfinished issues that record it in `repository`,
/// since two checkouts that claimed it at once both recorded it: Multica writes metadata without
/// conditions. The issue with the lowest number holds the branch. Of two such calls, the one that
/// reads last sees both records, so whichever it is removes the record that lost, its own or the
/// other's, and one record remains in either order. When `issue` lost, its record is removed and it
/// is refused as [`BranchError::Taken`]. A losing record without a repository is left, since its
/// branch may be another repository's. When the other's losing record cannot be removed, `issue`
/// withdraws its own, so the other's alone remains and keeps the branch; when neither can be, the
/// two records stay and [`sole`] refuses both until a person removes one.
pub(crate) fn record(
    multica: &Multica,
    issue: &Issue,
    branch: &str,
    repository: &RepositoryIdentity,
) -> Result<(), BranchError> {
    record_repository(multica, issue, repository)?;
    if issue.metadata.contains_key(BRANCH_KEY) {
        return Ok(());
    }
    multica.set_metadata(&issue.id, BRANCH_KEY, branch)?;
    let others: Vec<Issue> = multica
        .issues_with_metadata(BRANCH_KEY, branch, &multica.status_catalog()?.unfinished())?
        .into_iter()
        .filter(|other| other.id != issue.id && may_be_in(other, repository))
        .collect();
    if let Some(holder) = others
        .iter()
        .filter(|other| other.number < issue.number)
        .min_by_key(|other| other.number)
    {
        return Err(match multica.delete_metadata(&issue.id, BRANCH_KEY) {
            Ok(()) => BranchError::Taken {
                branch: branch.to_owned(),
                holder: holder.key.clone(),
            },
            Err(cause) => BranchError::Unsettled {
                branch: branch.to_owned(),
                keys: vec![holder.key.clone(), issue.key.clone()],
                cause: Box::new(cause),
            },
        });
    }
    for lost in others.iter().filter(
        |other| matches!(recorded_repository(other), Ok(Some(recorded)) if recorded == *repository),
    ) {
        if let Err(cause) = multica.delete_metadata(&lost.id, BRANCH_KEY) {
            return Err(match multica.delete_metadata(&issue.id, BRANCH_KEY) {
                Ok(()) => BranchError::Withdrawn {
                    branch: branch.to_owned(),
                    key: issue.key.clone(),
                    holder: lost.key.clone(),
                    cause: Box::new(cause),
                },
                Err(_) => BranchError::Unsettled {
                    branch: branch.to_owned(),
                    keys: vec![issue.key.clone(), lost.key.clone()],
                    cause: Box::new(cause),
                },
            });
        }
    }
    Ok(())
}

/// Records `repository` on `issue` when it records none, so that the issue is read among those of
/// the repository ([`recording`]).
pub(crate) fn record_repository(
    multica: &Multica,
    issue: &Issue,
    repository: &RepositoryIdentity,
) -> Result<(), MulticaError> {
    if issue.metadata.contains_key(REPOSITORY_KEY) {
        return Ok(());
    }
    multica.set_metadata(&issue.id, REPOSITORY_KEY, repository.as_str())
}

/// Moves `issue`'s record from the branch it records to `branch`, as [`record`] records a first
/// one: an issue that recorded `branch` at the same moment with a lower number keeps it, and `issue`
/// is then left recording no branch.
pub(crate) fn rebind(
    multica: &Multica,
    issue: &Issue,
    branch: &str,
    repository: &RepositoryIdentity,
) -> Result<(), BranchError> {
    multica.delete_metadata(&issue.id, BRANCH_KEY)?;
    let mut unbound = issue.clone();
    unbound.metadata.remove(BRANCH_KEY);
    record(multica, &unbound, branch, repository)
}

/// Refuses `issue`'s record of `branch` while another of `recording`, the unfinished issues that
/// record the repository, records it too. Two such records are left by claims made at one moment
/// whose losing record could not be removed, or by a finished issue opened again after another
/// took its branch. Nothing tells the two apart, so neither issue is guessed to hold the branch: a
/// person removes one record.
pub(crate) fn sole(issue: &Issue, branch: &str, recording: &[Issue]) -> Result<(), BranchError> {
    let mut keys: Vec<IssueKey> = recording
        .iter()
        .filter(|other| {
            other.id != issue.id
                && matches!(recorded(other), Ok(Some(recorded)) if recorded == branch)
        })
        .map(|other| other.key.clone())
        .collect();
    if keys.is_empty() {
        return Ok(());
    }
    keys.insert(0, issue.key.clone());
    Err(BranchError::Shared {
        branch: branch.to_owned(),
        keys,
    })
}

/// Refuses `branch` as the branch an issue is to record in `repository`: the base branch
/// `base_branch`, where step commits would land on what every issue starts from, or a branch an
/// unfinished issue other than `issue` records there, since a branch holds the work of one issue.
/// `issue` is `None` for an issue not created yet.
pub(crate) fn claim(
    multica: &Multica,
    catalog: &StatusCatalog,
    issue: Option<&IssueId>,
    branch: &str,
    base_branch: &str,
    repository: &RepositoryIdentity,
) -> Result<(), BranchError> {
    if branch == base_branch {
        return Err(BranchError::BaseBranch {
            branch: branch.to_owned(),
        });
    }
    let holder = multica
        .issues_with_metadata(BRANCH_KEY, branch, &catalog.unfinished())?
        .into_iter()
        .find(|other| Some(&other.id) != issue && may_be_in(other, repository));
    match holder {
        Some(holder) => Err(BranchError::Taken {
            branch: branch.to_owned(),
            holder: holder.key,
        }),
        None => Ok(()),
    }
}

/// The issues that record a branch in a repository, told apart by whether one of them is the
/// issue of the work on it.
#[derive(Debug)]
pub(crate) enum OnBranch {
    /// None records it.
    Nothing,
    /// The one unfinished issue that records it, whose work the branch holds.
    Unfinished(Issue),
    /// The one issue that records it, finished: the branch held its work last.
    Finished(Issue),
    /// Several issues record it and all are finished, as when the branch was used again after
    /// each ended. Multica does not say which recorded it last, and an issue the roadmap made
    /// early can record it after one made later, so none of them is the branch's.
    SeveralFinished(Vec<Issue>),
}

impl OnBranch {
    /// The issue of the work on the branch: the unfinished one, or else the one finished issue.
    pub(crate) fn issue(self) -> Option<Issue> {
        match self {
            Self::Unfinished(issue) | Self::Finished(issue) => Some(issue),
            Self::Nothing | Self::SeveralFinished(_) => None,
        }
    }
}

/// The issues that record `branch` in `repository`, as Multica lists them. Several unfinished are
/// refused rather than guessed between.
pub(crate) fn issue_on(
    multica: &Multica,
    catalog: &StatusCatalog,
    branch: &str,
    repository: &RepositoryIdentity,
) -> Result<OnBranch, BranchError> {
    let unfinished = catalog.unfinished();
    let (mut open, finished): (Vec<Issue>, Vec<Issue>) = multica
        .issues_with_metadata(BRANCH_KEY, branch, &catalog.all())?
        .into_iter()
        .filter(|issue| may_be_in(issue, repository))
        .partition(|issue| unfinished.contains(&issue.status));
    if open.len() > 1 {
        return Err(BranchError::Several {
            branch: branch.to_owned(),
            keys: open.into_iter().map(|issue| issue.key).collect(),
        });
    }
    Ok(match (open.pop(), <[Issue; 1]>::try_from(finished)) {
        (Some(issue), _) => OnBranch::Unfinished(issue),
        (None, Ok([issue])) => OnBranch::Finished(issue),
        (None, Err(finished)) if finished.is_empty() => OnBranch::Nothing,
        (None, Err(finished)) => OnBranch::SeveralFinished(finished),
    })
}

/// The issues that record `branch` in `repository`: the unfinished one among `recording`, the
/// unfinished issues that record `repository` as just listed, or else as Multica tells them
/// ([`issue_on`]). Several among `recording` are refused.
pub(crate) fn issue_on_listed(
    multica: &Multica,
    catalog: &StatusCatalog,
    recording: &[Issue],
    branch: &str,
    repository: &RepositoryIdentity,
) -> Result<OnBranch, BranchError> {
    let listed: Vec<&Issue> = recording
        .iter()
        .filter(|issue| matches!(recorded(issue), Ok(Some(recorded)) if recorded == branch))
        .collect();
    match listed[..] {
        [] => issue_on(multica, catalog, branch, repository),
        [issue] => Ok(OnBranch::Unfinished(issue.clone())),
        _ => Err(BranchError::Several {
            branch: branch.to_owned(),
            keys: listed.iter().map(|issue| issue.key.clone()).collect(),
        }),
    }
}

/// Of `branches`, those the remote has, fetched with `base_branch` in one fetch so that their
/// changes can be read with [`changed_paths`]. A base branch older than theirs would count what it
/// gained since as their changes.
pub(crate) fn fetch_pushed(
    git: &Git,
    branches: &[&str],
    base_branch: &str,
) -> Result<BTreeSet<String>, GitError> {
    let pushed: BTreeSet<String> = git.remote_branches(branches)?.into_iter().collect();
    if !pushed.is_empty() {
        let mut fetched: Vec<&str> = pushed.iter().map(String::as_str).collect();
        fetched.push(base_branch);
        git.fetch_branches(&fetched)?;
    }
    Ok(pushed)
}

/// The paths the pushed `branch` changed since it left `base_branch`.
pub(crate) fn changed_paths(
    git: &Git,
    branch: &str,
    base_branch: &str,
) -> Result<Vec<String>, GitError> {
    git.changed_on(branch, base_branch)
}

/// How the checkout came to be on the issue's branch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Followed {
    /// It was on the branch, and the remote's held nothing more.
    Stayed,
    /// It moved to the local branch, and the remote's held nothing more.
    Switched,
    /// It is on the local branch, brought forward to the remote's, which held commits pushed from
    /// elsewhere.
    CaughtUp,
    /// It moved to a new local branch made from the remote's.
    TrackedRemote,
    /// It is a run's, on a branch of the run's own that follows the issue's.
    InRun,
    /// It moved to a branch made now at the commit it was on.
    Created {
        /// The branch it was on, or `None` for a detached HEAD.
        from: Option<String>,
    },
}

impl Followed {
    /// How the checkout came onto the branch, as a phrase after the branch's name.
    pub(crate) fn how(&self) -> String {
        match self {
            Self::Stayed => "where the checkout already was".to_owned(),
            Self::Switched => "the existing local branch".to_owned(),
            Self::CaughtUp => {
                "the existing local branch, brought forward to what was pushed from elsewhere"
                    .to_owned()
            }
            Self::TrackedRemote => "made from the remote's, where someone pushed it".to_owned(),
            Self::InRun => "which this run follows on a branch of its own".to_owned(),
            Self::Created { from: Some(from) } => format!("made now from `{from}`"),
            Self::Created { from: None } => "made now from the detached HEAD".to_owned(),
        }
    }
}

/// Why an issue's branch cannot be told, chosen or followed.
#[derive(Debug, thiserror::Error)]
pub(crate) enum BranchError {
    #[error(transparent)]
    Git(#[from] GitError),
    #[error(transparent)]
    Multica(#[from] MulticaError),
    #[error(
        "this checkout and the remote's `{branch}` each hold commits the other lacks; bring them together in this checkout before continuing"
    )]
    Diverged { branch: String },
    #[error(
        "{key} records something other than text under the metadata key `{metadata}`; a person must correct or remove it on the issue"
    )]
    Unreadable {
        key: IssueKey,
        metadata: &'static str,
    },
    #[error(
        "{key} records its branch in the repository `{recorded}`, and this checkout is of `{here}`; work on it in a checkout of that repository"
    )]
    OtherRepository {
        key: IssueKey,
        recorded: RepositoryIdentity,
        here: RepositoryIdentity,
    },
    #[error(
        "`{branch}` is the base branch, which every issue's work starts from; name a branch of the issue's own"
    )]
    BaseBranch { branch: String },
    #[error(
        "`{branch}` is the branch of {holder}, which is not finished, and a branch holds the work of one issue; name another branch"
    )]
    Taken { branch: String, holder: IssueKey },
    #[error(
        "{key} records `{recorded}` as its branch, and an issue keeps the branch it first recorded; open it without `branch`"
    )]
    Differs { key: IssueKey, recorded: String },
    #[error("the issues {} all record `{branch}` as their branch, so this session cannot tell which it works on; open one of them with open_issue and a branch of its own", keys.iter().map(ToString::to_string).collect::<Vec<_>>().join(", "))]
    Several { branch: String, keys: Vec<IssueKey> },
    #[error(
        "`{branch}` was recorded for {key} at the same moment as for {holder}, whose record could not be removed ({cause}), so {key}'s was withdrawn and {holder} keeps the branch; name another branch for {key}"
    )]
    Withdrawn {
        branch: String,
        key: IssueKey,
        holder: IssueKey,
        cause: Box<MulticaError>,
    },
    #[error(
        "{} recorded `{branch}` at the same moment, and the record that lost could not be removed ({cause}); remove `steprail.branch` from all but one with `multica issue metadata delete <key> --key steprail.branch`",
        keys.iter().map(ToString::to_string).collect::<Vec<_>>().join(" and ")
    )]
    Unsettled {
        branch: String,
        keys: Vec<IssueKey>,
        cause: Box<MulticaError>,
    },
    #[error(
        "the unfinished issues {} all record `{branch}` in this repository, and a branch holds the work of one issue; which holds it cannot be told, so remove `steprail.branch` from all but one with `multica issue metadata delete <key> --key steprail.branch`",
        keys.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
    )]
    Shared { branch: String, keys: Vec<IssueKey> },
}

/// Moves a person's checkout to `branch`: the remote's when someone pushed it, brought into the
/// local branch, or else the local one, or else a new one at HEAD. Uncommitted changes come along
/// as `git switch` carries them.
pub(crate) fn follow(git: &Git, branch: &str) -> Result<Followed, BranchError> {
    let branch = branch.to_owned();
    let current = git.current_branch()?;
    let on_it = current.as_deref() == Some(branch.as_str());
    let local = on_it || git.has_local_branch(&branch)?;
    if git.has_remote_branch(&branch)? {
        git.fetch_branch(&branch)?;
        if !local {
            git.switch_tracking(&branch)?;
            return Ok(Followed::TrackedRemote);
        }
        let standing = git.standing(&branch)?;
        if standing == Standing::Diverged {
            return Err(BranchError::Diverged { branch });
        }
        if !on_it {
            git.switch(&branch)?;
        }
        return Ok(match standing {
            Standing::Behind => {
                git.fast_forward(&branch)?;
                Followed::CaughtUp
            }
            _ if on_it => Followed::Stayed,
            _ => Followed::Switched,
        });
    }
    if on_it {
        return Ok(Followed::Stayed);
    }
    if local {
        git.switch(&branch)?;
        return Ok(Followed::Switched);
    }
    git.switch_new(&branch)?;
    Ok(Followed::Created { from: current })
}

/// Where a run's checkout starts on its issue's branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FollowedInRun {
    /// At the remote's branch, which holds what earlier runs and sessions pushed.
    Pushed,
    /// At commits an earlier run in this checkout made and did not push, which follow the remote's.
    Unpushed,
    /// Where the daemon checked it out, since nobody has pushed the branch yet.
    New,
}

impl FollowedInRun {
    /// Where the run starts, as a phrase after the branch's name.
    pub(crate) fn how(self) -> &'static str {
        match self {
            Self::Pushed => "from what was pushed to it",
            Self::Unpushed => "from the commits an earlier run here did not push",
            Self::New => "which nobody has pushed yet, from where the daemon checked out",
        }
    }
}

/// Starts a run's checkout on `branch` while it stays on the branch the daemon made for the run.
/// The daemon's checkouts of a repository are worktrees of one repository, and git checks a branch
/// out in one worktree only, so a run that checked out `branch` would keep every other agent's run
/// on the issue from starting on this machine. The run's branch moves to the remote's `branch`,
/// carrying uncommitted changes, unless it holds commits of its own: those stay when they follow
/// the remote's, and are refused when the two diverged.
pub(crate) fn follow_in_run(git: &Git, branch: &str) -> Result<FollowedInRun, BranchError> {
    if !git.has_remote_branch(branch)? {
        return Ok(FollowedInRun::New);
    }
    git.fetch_branch(branch)?;
    if !git.holds_unpushed_work()? {
        git.catch_up_to_remote(branch)?;
        return Ok(FollowedInRun::Pushed);
    }
    if git.lacked_commits(branch)?.is_empty() {
        Ok(FollowedInRun::Unpushed)
    } else {
        Err(BranchError::Diverged {
            branch: branch.to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn commit(dir: &Path, message: &str) {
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
    }

    /// A bare remote with one commit on `main`, and `count` clones of it.
    fn clones(root: &Path, count: usize) -> Vec<std::path::PathBuf> {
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
        let seed = root.join("seed");
        git(root, &["clone", "--quiet", "remote.git", "seed"]);
        commit(&seed, "start");
        git(&seed, &["push", "--quiet", "origin", "main"]);
        (0..count)
            .map(|index| {
                let name = format!("clone-{index}");
                git(root, &["clone", "--quiet", "remote.git", &name]);
                root.join(name)
            })
            .collect()
    }

    const BRANCH: &str = "steprail/APP-12";

    /// A `multica` that lists `listed.json` beside it as the issues recording a branch and appends
    /// each metadata write to `writes` as its verb, issue and key, refusing to delete from an
    /// issue while `refuse-delete-<id>` is beside it.
    const FAKE_MULTICA: &str = r#"#!/bin/sh
dir="$(dirname "$0")"
case "$1 $2" in
  "issue list") printf '{"issues": %s, "has_more": false}' "$(cat "$dir/listed.json")" ;;
  "issue-status list") printf '%s' '[{"key": "todo", "category": "todo"}, {"key": "done", "category": "done"}]' ;;
  "issue metadata")
    [ "$3" = delete ] && [ -f "$dir/refuse-delete-$4" ] && { echo "refused" >&2; exit 1; }
    echo "$3 $4 $6" >> "$dir/writes" ;;
  *) echo "unexpected: $*" >&2; exit 1 ;;
esac
"#;

    const REPOSITORY: &str = "example.com/acme/app";

    /// APP-`number`, which records `metadata`, as Multica lists it.
    fn listed(number: u32, metadata: &serde_json::Value) -> serde_json::Value {
        serde_json::json!({"id": format!("issue-{number}"), "identifier": format!("APP-{number}"),
            "number": number, "title": "", "status": "todo", "metadata": metadata})
    }

    /// Records `steprail/shared` for APP-`number`, which records nothing yet, while `others` record
    /// it too and the issues `refusing` numbers refuse deletes, and returns what that did and the
    /// metadata it wrote.
    fn record_racing(
        number: u32,
        others: &[serde_json::Value],
        refusing: &[u32],
    ) -> (Result<(), BranchError>, String) {
        let root = tempfile::tempdir().unwrap();
        for refusing in refusing {
            std::fs::write(
                root.path().join(format!("refuse-delete-issue-{refusing}")),
                "",
            )
            .unwrap();
        }
        let multica = root.path().join("multica");
        std::fs::write(&multica, FAKE_MULTICA).unwrap();
        std::fs::set_permissions(
            &multica,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .unwrap();
        let recorded = serde_json::json!({"steprail.branch": "steprail/shared", "steprail.repository": REPOSITORY});
        let mut all = vec![listed(number, &recorded)];
        all.extend_from_slice(others);
        std::fs::write(
            root.path().join("listed.json"),
            serde_json::Value::from(all).to_string(),
        )
        .unwrap();
        let issue = Multica::new(multica.clone())
            .issues_with_metadata(BRANCH_KEY, "steprail/shared", &[StatusKey::todo()])
            .unwrap()
            .into_iter()
            .map(|mut issue| {
                issue.metadata.clear();
                issue
            })
            .next()
            .unwrap();
        let recorded = record(
            &Multica::new(multica),
            &issue,
            "steprail/shared",
            &RepositoryIdentity::recorded(REPOSITORY),
        );
        let writes = std::fs::read_to_string(root.path().join("writes")).unwrap_or_default();
        (recorded, writes)
    }

    #[test]
    fn of_two_issues_recording_one_branch_at_once_the_lower_number_holds_it_whichever_reads_last() {
        let here = serde_json::json!({"steprail.branch": "steprail/shared", "steprail.repository": REPOSITORY});
        let (lost, writes) = record_racing(13, &[listed(12, &here)], &[]);
        let Err(BranchError::Taken { holder, .. }) = lost else {
            panic!("the later issue kept the branch: {lost:?}");
        };
        assert_eq!(holder.as_ref(), "APP-12");
        assert_eq!(
            writes,
            "set issue-13 steprail.repository\nset issue-13 steprail.branch\ndelete issue-13 steprail.branch\n"
        );

        let elsewhere = serde_json::json!({"steprail.branch": "steprail/shared", "steprail.repository": "example.com/acme/other"});
        let unknown = serde_json::json!({"steprail.branch": "steprail/shared"});
        let (held, writes) = record_racing(
            12,
            &[
                listed(13, &here),
                listed(14, &elsewhere),
                listed(15, &unknown),
            ],
            &[],
        );
        held.unwrap();
        assert_eq!(
            writes,
            "set issue-12 steprail.repository\nset issue-12 steprail.branch\ndelete issue-13 steprail.branch\n"
        );

        let (lost, _) = record_racing(13, &[listed(12, &unknown)], &[]);
        assert!(matches!(lost, Err(BranchError::Taken { .. })));
    }

    #[test]
    fn a_losing_record_that_cannot_be_removed_leaves_one_record_or_refuses_both() {
        let here = serde_json::json!({"steprail.branch": "steprail/shared", "steprail.repository": REPOSITORY});
        let (withdrawn, writes) = record_racing(12, &[listed(13, &here)], &[13]);
        let Err(BranchError::Withdrawn { key, holder, .. }) = withdrawn else {
            panic!("the winner kept its record beside one it could not remove: {withdrawn:?}");
        };
        assert_eq!((key.as_ref(), holder.as_ref()), ("APP-12", "APP-13"));
        assert_eq!(
            writes,
            "set issue-12 steprail.repository\nset issue-12 steprail.branch\ndelete issue-12 steprail.branch\n"
        );
        let (stuck, _) = record_racing(12, &[listed(13, &here)], &[12, 13]);
        assert!(
            matches!(stuck, Err(BranchError::Unsettled { .. })),
            "{stuck:?}"
        );
        let (stuck, _) = record_racing(13, &[listed(12, &here)], &[13]);
        assert!(
            matches!(stuck, Err(BranchError::Unsettled { .. })),
            "{stuck:?}"
        );
    }

    #[test]
    fn a_branch_two_unfinished_issues_record_is_taken_as_neither_s() {
        let root = tempfile::tempdir().unwrap();
        let multica = root.path().join("multica");
        std::fs::write(&multica, FAKE_MULTICA).unwrap();
        std::fs::set_permissions(
            &multica,
            std::os::unix::fs::PermissionsExt::from_mode(0o755),
        )
        .unwrap();
        let recording = |number: u32, branch: &str| {
            listed(
                number,
                &serde_json::json!({"steprail.branch": branch, "steprail.repository": REPOSITORY}),
            )
        };
        let all = vec![
            recording(5, "steprail/shared"),
            recording(9, "steprail/shared"),
            recording(7, "other"),
        ];
        std::fs::write(
            root.path().join("listed.json"),
            serde_json::Value::from(all).to_string(),
        )
        .unwrap();
        let listed = Multica::new(multica)
            .issues_with_metadata(BRANCH_KEY, "steprail/shared", &[StatusKey::todo()])
            .unwrap();
        let Err(BranchError::Shared { keys, .. }) = sole(&listed[1], "steprail/shared", &listed)
        else {
            panic!("a branch two unfinished issues record was taken as one's");
        };
        let keys: Vec<&str> = keys.iter().map(AsRef::as_ref).collect();
        assert_eq!(keys, ["APP-9", "APP-5"]);
        assert!(sole(&listed[2], "other", &listed).is_ok());
    }

    fn follow(git: &Git) -> Result<Followed, BranchError> {
        super::follow(git, BRANCH)
    }

    #[test]
    fn a_checkout_behind_the_remote_branch_catches_up_and_a_diverged_one_is_left_where_it_was() {
        let root = tempfile::tempdir().unwrap();
        let [ours, theirs] = <[_; 2]>::try_from(clones(root.path(), 2)).unwrap();
        git(
            &theirs,
            &["switch", "--quiet", "--create", "steprail/APP-12"],
        );
        commit(&theirs, "their step");
        git(&theirs, &["push", "--quiet", "origin", "steprail/APP-12"]);
        let mine = Git::discover(&ours).unwrap();
        assert_eq!(follow(&mine).unwrap(), Followed::TrackedRemote);

        commit(&theirs, "their next step");
        git(&theirs, &["push", "--quiet", "origin", "steprail/APP-12"]);
        git(&ours, &["switch", "--quiet", "main"]);
        assert_eq!(follow(&mine).unwrap(), Followed::CaughtUp);
        assert_eq!(git(&ours, &["log", "-1", "--format=%s"]), "their next step");

        commit(&ours, "my step");
        commit(&theirs, "their third step");
        git(&theirs, &["push", "--quiet", "origin", "steprail/APP-12"]);
        git(&ours, &["switch", "--quiet", "main"]);
        assert!(matches!(follow(&mine), Err(BranchError::Diverged { .. })));
        assert_eq!(git(&ours, &["branch", "--show-current"]), "main");
    }

    #[test]
    fn the_paths_a_pushed_branch_and_this_checkout_changed_are_read_from_git() {
        let root = tempfile::tempdir().unwrap();
        let [ours, theirs] = <[_; 2]>::try_from(clones(root.path(), 2)).unwrap();
        std::fs::write(theirs.join("later.txt"), "on main after our clone").unwrap();
        git(&theirs, &["add", "later.txt"]);
        commit(&theirs, "later on main");
        git(&theirs, &["push", "--quiet", "origin", "main"]);
        git(
            &theirs,
            &["switch", "--quiet", "--create", "steprail/APP-7"],
        );
        std::fs::write(theirs.join("form.txt"), "form").unwrap();
        git(&theirs, &["add", "form.txt"]);
        commit(&theirs, "their step");
        git(&theirs, &["push", "--quiet", "origin", "steprail/APP-7"]);

        let mine = Git::discover(&ours).unwrap();
        assert_eq!(
            fetch_pushed(&mine, &["steprail/APP-7", "steprail/APP-9"], "main").unwrap(),
            BTreeSet::from(["steprail/APP-7".to_owned()])
        );
        assert_eq!(
            changed_paths(&mine, "steprail/APP-7", "main").unwrap(),
            ["form.txt"]
        );

        let base = mine.base_commit("main").unwrap();
        std::fs::write(ours.join("committed.txt"), "x").unwrap();
        git(&ours, &["add", "committed.txt"]);
        commit(&ours, "my step");
        std::fs::write(ours.join("staged.txt"), "x").unwrap();
        git(&ours, &["add", "staged.txt"]);
        std::fs::write(ours.join("new file.txt"), "x").unwrap();
        assert_eq!(
            mine.changed_since(&base).unwrap(),
            ["committed.txt", "new file.txt", "staged.txt"]
        );
    }

    #[test]
    fn a_person_keeps_their_unpushed_branch_where_they_made_it() {
        let root = tempfile::tempdir().unwrap();
        let [checkout, upstream] = <[_; 2]>::try_from(clones(root.path(), 2)).unwrap();
        git(&checkout, &["branch", "steprail/APP-12"]);
        let old_base = git(&checkout, &["rev-parse", "steprail/APP-12"]);
        commit(&upstream, "later on main");
        git(&upstream, &["push", "--quiet", "origin", "main"]);
        git(&checkout, &["pull", "--quiet", "--ff-only"]);
        let repository = Git::discover(&checkout).unwrap();

        assert_eq!(follow(&repository).unwrap(), Followed::Switched);
        assert_eq!(git(&checkout, &["rev-parse", "HEAD"]), old_base);
    }

    #[test]
    fn runs_in_worktrees_of_one_repository_all_start_on_the_issue_branch_on_branches_of_their_own()
    {
        let root = tempfile::tempdir().unwrap();
        let [cache] = <[_; 1]>::try_from(clones(root.path(), 1)).unwrap();
        let worktree = |name: &str| {
            git(
                &cache,
                &[
                    "worktree",
                    "add",
                    "--quiet",
                    "-b",
                    &format!("agent/{name}"),
                    root.path().join(name).to_str().unwrap(),
                    "origin/main",
                ],
            );
            root.path().join(name)
        };
        let (one, two) = (worktree("one"), worktree("two"));
        let (first, second) = (Git::discover(&one).unwrap(), Git::discover(&two).unwrap());

        assert_eq!(follow_in_run(&first, BRANCH).unwrap(), FollowedInRun::New);
        commit(&one, "one's step");
        first.push(BRANCH).unwrap();

        std::fs::write(two.join("notes.txt"), "uncommitted").unwrap();
        assert_eq!(
            follow_in_run(&second, BRANCH).unwrap(),
            FollowedInRun::Pushed
        );
        assert_eq!(git(&two, &["log", "-1", "--format=%s"]), "one's step");
        assert_eq!(git(&two, &["branch", "--show-current"]), "agent/two");
        assert!(two.join("notes.txt").exists());

        commit(&two, "two's unpushed step");
        assert_eq!(
            follow_in_run(&second, BRANCH).unwrap(),
            FollowedInRun::Unpushed
        );
        assert_eq!(
            git(&two, &["log", "-1", "--format=%s"]),
            "two's unpushed step"
        );

        commit(&one, "one's next step");
        first.push(BRANCH).unwrap();
        assert!(matches!(
            follow_in_run(&second, BRANCH),
            Err(BranchError::Diverged { .. })
        ));
    }
}
