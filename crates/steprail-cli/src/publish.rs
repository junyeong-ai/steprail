//! `steprail publish`: writes what this checkout holds of its issue's work to the issue as a
//! snapshot, outside any agent CLI. The repository's tooling calls it as often as it likes; it
//! writes only what changed, or what is about to expire.

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::{self, Write as _};
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use steprail_contract::{
    PublishReport, PublishedPaths, PublishedScopes, PullRequestCommand, ScopePrefix, ScopesCommand,
    Skip, SnapshotPaths, WorktreeOutcome, WorktreeReport,
};
use steprail_multica::{
    Issue, IssueKey, IssueScope, Multica, MulticaError, ProjectId, Repository, RepositoryIdentity,
    StatusCatalog,
};
use steprail_process::{Captured, output_within};

use crate::base_branch::{self, BaseBranch, BaseBranchError};
use crate::base_commit::{Base, BaseError};
use crate::git::{CommitSha, Git, GitError};
use crate::in_zone::{self, InZone};
use crate::issue_branch::{self, BranchError, OnBranch};
use crate::output;
use crate::planned_scopes::{self, DeclareError, Declared, Planned};
use crate::requirement_sources::Asked;
use crate::scope_notice::{self, NoticeError, Notices};
use crate::snapshot::{
    self, CheckoutId, Oversized, PathsShown, Published, Scope, ScopesFrom, Snapshot,
};
use crate::timeout::Failed;
use crate::work_in_flight;

/// What a publish is asked to do.
#[derive(Debug, Clone)]
pub(crate) enum Publishing {
    /// Write the checkout's work, holding for `valid_for`. `issue` names the issue to record the
    /// current branch for when neither records anything yet; `take_over` writes even over another
    /// checkout's snapshot that still holds.
    Work {
        valid_for: SignedDuration,
        issue: Option<String>,
        take_over: bool,
    },
    /// Remove the issue's snapshot, whichever checkout wrote it, and withdraw the scope notices it
    /// put on other issues, finished or not: `issue`'s, from any checkout of its repository, or
    /// else the one the current branch records.
    Clear { issue: Option<String> },
    /// Declare `scopes` as the planned scopes of the issue, in place of those it declared before,
    /// writing no snapshot: `issue`'s, from any checkout of its repository, or else the one the
    /// current branch records.
    Planned {
        issue: Option<String>,
        scopes: Vec<String>,
    },
}

/// What a publish did.
#[derive(Debug)]
pub(crate) enum Outcome {
    /// Another publish holds this worktree.
    Busy,
    /// There is nothing to publish here.
    Nothing(Nothing),
    /// The snapshot was removed, and the scope notices it recorded withdrawn.
    Cleared { key: IssueKey, notices: Notices },
    /// The issue's planned scopes were declared.
    Planned { key: IssueKey, declared: Declared },
    /// The snapshot says the same and holds long enough, so nothing was written.
    Unchanged {
        key: IssueKey,
        until: Timestamp,
        notices: Notices,
        /// How many changed paths the scopes command was not given, their names holding a line
        /// break.
        unlisted: usize,
    },
    Published {
        key: IssueKey,
        snapshot: Snapshot,
        notices: Notices,
        /// As for [`Outcome::Unchanged`].
        unlisted: usize,
    },
}

impl Outcome {
    /// As the publish report tells it.
    fn reported(&self) -> WorktreeOutcome {
        match self {
            Self::Busy => WorktreeOutcome::Skipped(Skip::Busy),
            Self::Nothing(nothing) => WorktreeOutcome::Skipped(match nothing {
                Nothing::Detached => Skip::Detached,
                Nothing::OtherBranch { expected, current } => Skip::OtherBranch {
                    expected: expected.clone(),
                    current: current.clone(),
                },
                Nothing::NoIssue { branch } => Skip::NoIssue {
                    branch: branch.clone(),
                },
                Nothing::SeveralFinished { branch, keys } => Skip::SeveralFinished {
                    branch: branch.clone(),
                    issues: keys.iter().map(ToString::to_string).collect(),
                },
                Nothing::BaseBranch { branch } => Skip::BaseBranch {
                    branch: branch.clone(),
                },
                Nothing::Finished { key } => Skip::Finished {
                    issue: key.to_string(),
                },
                Nothing::HandedOver { key } => Skip::HandedOver {
                    issue: key.to_string(),
                },
                Nothing::Gone => Skip::Gone,
            }),
            Self::Cleared { key, notices } => WorktreeOutcome::Cleared {
                issue: key.to_string(),
                notices: notices.reported(),
            },
            Self::Planned { key, declared } => WorktreeOutcome::Planned {
                issue: key.to_string(),
                scopes: declared.scopes.keys().map(ToString::to_string).collect(),
                changed: declared.changed,
            },
            Self::Unchanged {
                key,
                until,
                notices,
                unlisted,
            } => WorktreeOutcome::Unchanged {
                issue: key.to_string(),
                valid_until: *until,
                paths_with_line_breaks: *unlisted,
                notices: notices.reported(),
            },
            Self::Published {
                key,
                snapshot,
                notices,
                unlisted,
            } => WorktreeOutcome::Published {
                issue: key.to_string(),
                valid_until: snapshot.valid_until,
                paths: match snapshot.paths_shown {
                    PathsShown::Listed => PublishedPaths::Listed {
                        total: snapshot.paths_total,
                        listed: snapshot.paths.len(),
                    },
                    PathsShown::Withheld => PublishedPaths::Withheld {
                        total: snapshot.paths_total,
                    },
                },
                scopes: match snapshot.scopes_from {
                    ScopesFrom::Command => PublishedScopes::Command {
                        names: snapshot.scopes.keys().map(ToString::to_string).collect(),
                    },
                    ScopesFrom::NoCommand => PublishedScopes::NoCommand,
                },
                paths_with_line_breaks: *unlisted,
                notices: notices.reported(),
            },
        }
    }

    /// How many scope notices it could not bring up to date, which the next publish tries again.
    pub(crate) fn failed_notices(&self) -> usize {
        match self {
            Self::Cleared { notices, .. }
            | Self::Unchanged { notices, .. }
            | Self::Published { notices, .. } => notices.failed.len(),
            Self::Busy | Self::Nothing(_) | Self::Planned { .. } => 0,
        }
    }
}

/// Why there is nothing to publish, which a periodic publish meets on any branch.
#[derive(Debug)]
pub(crate) enum Nothing {
    Detached,
    /// HEAD is on another branch than the publish expects.
    OtherBranch {
        expected: String,
        current: String,
    },
    NoIssue {
        branch: String,
    },
    SeveralFinished {
        branch: String,
        keys: Vec<IssueKey>,
    },
    BaseBranch {
        branch: String,
    },
    Finished {
        key: IssueKey,
    },
    /// This checkout handed the issue over to another.
    HandedOver {
        key: IssueKey,
    },
    /// The worktree's directory was removed without telling git, which still lists it.
    Gone,
}

/// Why a publish wrote nothing it was asked to.
#[derive(Debug, thiserror::Error)]
pub(crate) enum PublishError {
    #[error(transparent)]
    Git(#[from] GitError),
    #[error(transparent)]
    Multica(#[from] MulticaError),
    #[error(transparent)]
    Branch(#[from] BranchError),
    #[error(transparent)]
    BaseBranch(#[from] BaseBranchError),
    #[error(transparent)]
    Base(#[from] BaseError),
    #[error("cannot hold this worktree to publish: {0}")]
    Hold(io::Error),
    #[error("cannot make this clone's id: {0}")]
    Id(getrandom::Error),
    #[error(transparent)]
    Scopes(#[from] ScopesUnread),
    #[error(transparent)]
    Planned(#[from] DeclareError),
    #[error(
        "{key} keeps something other than planned scopes under the metadata key `{}` ({reason}), so what it shares with other issues is not known; declare its planned scopes again with --planned",
        planned_scopes::KEY
    )]
    PlannedUnreadable { key: IssueKey, reason: String },
    #[error(transparent)]
    Oversized(#[from] Oversized),
    #[error("a snapshot valid for {0:#} would hold past the last time Steprail can write")]
    TooLong(SignedDuration),
    #[error(
        "{key} is published from another checkout, whose snapshot holds for {left:#} more; publish with --take-over to publish it from here, or remove its snapshot with --clear"
    )]
    HeldElsewhere { key: IssueKey, left: SignedDuration },
    #[error("{}", withdrawing(key, *kept, failed))]
    Withdrawing {
        key: IssueKey,
        /// Whether its snapshot stays, naming the issues in `failed`.
        kept: bool,
        failed: Vec<(IssueKey, NoticeError)>,
    },
}

/// Why `key`'s scope notices were not all withdrawn: those on the issues in `failed` could not be,
/// and its snapshot, when `kept`, stays naming them.
fn withdrawing(key: &IssueKey, kept: bool, failed: &[(IssueKey, NoticeError)]) -> String {
    let stays = if kept {
        ", and its snapshot stays, naming them"
    } else {
        ""
    };
    let mut text = format!(
        "the scope notices of {key} on these issues could not be withdrawn{stays}; clear it again to try them:"
    );
    for (other, error) in failed {
        let _ = write!(text, "\n- the notice on {other}: {error}");
    }
    text
}

/// Why the scopes command named no scopes a publish may write.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ScopesUnread {
    #[error("the scopes command could not be started: {0}")]
    Spawn(io::Error),
    #[error("the scopes command {failed}. Its output:\n{output}")]
    Failed { failed: Failed, output: String },
    #[error("the scopes command printed {0}")]
    Invalid(String),
    /// It printed scopes that begin with none of the prefixes the contract at the base commit
    /// declares.
    #[error("{}", outside(scopes, prefixes))]
    Outside {
        scopes: Vec<Scope>,
        prefixes: Vec<ScopePrefix>,
    },
}

/// Why `scopes` were refused: they begin with none of `prefixes`.
fn outside(scopes: &[Scope], prefixes: &[ScopePrefix]) -> String {
    format!(
        "the scopes command printed {}, which the contract at the base commit does not accept: a scope must begin with one of {}",
        snapshot::quoted(scopes.iter().map(Scope::as_str)),
        snapshot::quoted(prefixes.iter().map(AsRef::as_ref)),
    )
}

/// Publishes the work of the checkout `git` as `publishing` asks, at `now`, and only while it is on
/// `expected_branch` when that names one.
pub(crate) fn publish(
    git: &Git,
    multica: &Multica,
    publishing: &Publishing,
    expected_branch: Option<&str>,
    now: Timestamp,
) -> Result<Outcome, PublishError> {
    publish_worktree(
        git,
        &mut Reads::new(multica, git)?,
        publishing,
        expected_branch,
        now,
    )
}

/// What publishing every worktree of a clone did in each, in the order git lists them.
#[derive(Debug)]
pub(crate) struct WorktreeOutcomes(Vec<(PathBuf, Result<Outcome, PublishError>)>);

impl WorktreeOutcomes {
    /// What publishing the worktree at `root` alone did.
    pub(crate) fn one(root: PathBuf, outcome: Result<Outcome, PublishError>) -> Self {
        Self(vec![(root, outcome)])
    }

    /// As `steprail publish --format json` prints it.
    pub(crate) fn report(&self) -> PublishReport {
        PublishReport::new(
            self.0
                .iter()
                .map(|(root, outcome)| WorktreeReport {
                    root: root.display().to_string(),
                    outcome: match outcome {
                        Ok(outcome) => outcome.reported(),
                        Err(error) => WorktreeOutcome::Failed {
                            error: error.to_string(),
                        },
                    },
                })
                .collect(),
        )
    }

    /// How many worktrees could not be published, or published leaving a scope notice out of date.
    pub(crate) fn failed(&self) -> usize {
        self.0
            .iter()
            .filter(|(_, outcome)| {
                outcome
                    .as_ref()
                    .map_or(true, |outcome| outcome.failed_notices() > 0)
            })
            .count()
    }
}

/// Publishes the work of every worktree of the clone `git` is in whose branch an issue records,
/// holding for `valid_for`, at `now`. What the worktrees share is read of Multica once: the status
/// catalog, the unfinished issues that record the repository, and each project's repositories and
/// unfinished issues. A worktree that cannot be published does not keep the others from it.
pub(crate) fn publish_all(
    git: &Git,
    multica: &Multica,
    valid_for: SignedDuration,
    now: Timestamp,
) -> Result<WorktreeOutcomes, PublishError> {
    let mut reads = Reads::new(multica, git)?;
    let publishing = Publishing::Work {
        valid_for,
        issue: None,
        take_over: false,
    };
    Ok(WorktreeOutcomes(
        git.worktrees()?
            .into_iter()
            .map(|root| {
                let outcome = if root.is_dir() {
                    Git::discover(&root)
                        .map_err(PublishError::from)
                        .and_then(|worktree| {
                            publish_worktree(&worktree, &mut reads, &publishing, None, now)
                        })
                } else {
                    Ok(Outcome::Nothing(Nothing::Gone))
                };
                (root, outcome)
            })
            .collect(),
    ))
}

/// What a publish reads of Multica once, however many worktrees of the clone it publishes.
pub(crate) struct Reads<'a> {
    multica: &'a Multica,
    repository: RepositoryIdentity,
    catalog: StatusCatalog,
    /// The unfinished issues that record the repository: a branch one of them records is found
    /// without asking Multica for it, and each is compared with the issue published.
    recording: Vec<Issue>,
    /// The repositories each project lists, as first read.
    repositories: HashMap<ProjectId, Vec<Repository>>,
    /// The unfinished issues of each project, as first listed.
    project_issues: HashMap<ProjectId, Vec<Issue>>,
}

impl<'a> Reads<'a> {
    pub(crate) fn new(multica: &'a Multica, git: &Git) -> Result<Self, PublishError> {
        let repository = git.repository()?;
        let catalog = multica.status_catalog()?;
        let recording = issue_branch::recording(multica, &repository, &catalog.unfinished())?;
        Ok(Self {
            multica,
            repository,
            catalog,
            recording,
            repositories: HashMap::new(),
            project_issues: HashMap::new(),
        })
    }

    /// The repository of the checkout the reads were made for.
    pub(crate) fn repository(&self) -> &RepositoryIdentity {
        &self.repository
    }

    /// The workspace's statuses.
    pub(crate) fn catalog(&self) -> &StatusCatalog {
        &self.catalog
    }

    /// The unfinished issues that record the repository.
    pub(crate) fn recording(&self) -> &[Issue] {
        &self.recording
    }

    /// The unfinished issues that `issue`'s scopes are compared with ([`work_in_flight::compared`]):
    /// those of its project, and those of any project that record the repository.
    fn beside(&mut self, issue: &Issue) -> Result<Vec<Issue>, MulticaError> {
        let mut others = match &issue.project {
            None => Vec::new(),
            Some(project) => match self.project_issues.entry(project.clone()) {
                Entry::Occupied(listed) => listed.get().clone(),
                Entry::Vacant(unlisted) => unlisted
                    .insert(
                        self.multica
                            .issues(IssueScope::Project(project), &self.catalog.unfinished())?,
                    )
                    .clone(),
            },
        };
        for recording in &self.recording {
            if !others.iter().any(|other| other.id == recording.id) {
                others.push(recording.clone());
            }
        }
        others.retain(|other| work_in_flight::compared(issue, other));
        Ok(others)
    }

    /// The issues that record `branch` in the repository.
    pub(crate) fn issue_on(&self, branch: &str) -> Result<OnBranch, BranchError> {
        issue_branch::issue_on_listed(
            self.multica,
            &self.catalog,
            &self.recording,
            branch,
            &self.repository,
        )
    }

    /// The base branch of `issue`'s work in the worktree `git`.
    fn base_branch(&mut self, git: &Git, issue: &Issue) -> Result<BaseBranch, BaseBranchError> {
        let Some(project) = &issue.project else {
            return BaseBranch::of(git, &[]);
        };
        let repositories = match self.repositories.entry(project.clone()) {
            Entry::Occupied(read) => read.into_mut(),
            Entry::Vacant(unread) => {
                unread.insert(base_branch::repositories_of(self.multica, project)?)
            }
        };
        BaseBranch::of(git, repositories)
    }
}

/// Publishes the work of the worktree `git` as `publishing` asks, at `now`, with what `reads`
/// holds of Multica, and only while it is on `expected_branch` when that names one. The branch is
/// read once, so what is published is of the branch compared.
fn publish_worktree(
    git: &Git,
    reads: &mut Reads<'_>,
    publishing: &Publishing,
    expected_branch: Option<&str>,
    now: Timestamp,
) -> Result<Outcome, PublishError> {
    let Some(_held) = hold(git)? else {
        return Ok(Outcome::Busy);
    };
    let branch = git.current_branch()?;
    if let Some(expected) = expected_branch {
        match &branch {
            None => return Ok(Outcome::Nothing(Nothing::Detached)),
            Some(current) if current != expected => {
                return Ok(Outcome::Nothing(Nothing::OtherBranch {
                    expected: expected.to_owned(),
                    current: current.clone(),
                }));
            }
            Some(_) => {}
        }
    }
    match publishing {
        Publishing::Work {
            valid_for,
            issue,
            take_over,
        } => work(
            git,
            reads,
            branch,
            *valid_for,
            issue.as_deref(),
            *take_over,
            now,
        ),
        Publishing::Clear { issue } => match about(reads, issue.as_deref(), branch)? {
            Ok(issue) => clear(reads, &issue, now),
            Err(nothing) => Ok(Outcome::Nothing(nothing)),
        },
        Publishing::Planned { issue, scopes } => match about(reads, issue.as_deref(), branch)? {
            Ok(issue) => plan(git, reads, &issue, scopes, now),
            Err(nothing) => Ok(Outcome::Nothing(nothing)),
        },
    }
}

/// The issue a clear or a declaration is about: `key`'s, from any checkout of the repository it
/// records, or else the one of the work on `branch`, the worktree's, or why there is none.
fn about(
    reads: &Reads<'_>,
    key: Option<&str>,
    branch: Option<String>,
) -> Result<Result<Issue, Nothing>, PublishError> {
    if let Some(key) = key {
        let issue = reads.multica.issue(key)?;
        issue_branch::in_repository(&issue, &reads.repository)?;
        return Ok(Ok(issue));
    }
    let Some(branch) = branch else {
        return Ok(Err(Nothing::Detached));
    };
    on_branch(reads, branch)
}

/// The issue of the work on `branch`, unfinished or finished, or why there is none: no issue
/// records the branch, or several finished issues alone do.
fn on_branch(reads: &Reads<'_>, branch: String) -> Result<Result<Issue, Nothing>, PublishError> {
    Ok(match reads.issue_on(&branch)? {
        OnBranch::Unfinished(issue) | OnBranch::Finished(issue) => Ok(issue),
        OnBranch::SeveralFinished(issues) => Err(Nothing::SeveralFinished {
            branch,
            keys: issues.into_iter().map(|issue| issue.key).collect(),
        }),
        OnBranch::Nothing => Err(Nothing::NoIssue { branch }),
    })
}

/// Declares the scopes `names` names as `issue`'s planned scopes at `now`, held to the prefixes of
/// the contract at the base commit of the worktree `git`. A finished issue declares none.
fn plan(
    git: &Git,
    reads: &mut Reads<'_>,
    issue: &Issue,
    names: &[String],
    now: Timestamp,
) -> Result<Outcome, PublishError> {
    let key = issue.key.clone();
    if !reads.catalog.unfinished().contains(&issue.status) {
        return Ok(Outcome::Nothing(Nothing::Finished { key }));
    }
    let base = Base::read(git, reads.base_branch(git, issue)?)?;
    let command = base
        .contract
        .as_ref()
        .and_then(|contract| contract.scopes.as_ref());
    let scopes = planned_scopes::scopes_of(names, command)?;
    let declared = planned_scopes::declare(reads.multica, issue, scopes, now)?;
    Ok(Outcome::Planned { key, declared })
}

/// Publishes the work of the worktree `git`, on `branch`, on the issue `asked` names, recording
/// the branch for it, or else on the one the branch records, valid for `valid_for` from `now`, over
/// another checkout's snapshot that still holds when `take_over`.
fn work(
    git: &Git,
    reads: &mut Reads<'_>,
    branch: Option<String>,
    valid_for: SignedDuration,
    asked: Option<&str>,
    take_over: bool,
    now: Timestamp,
) -> Result<Outcome, PublishError> {
    let Some(branch) = branch else {
        return Ok(Outcome::Nothing(Nothing::Detached));
    };
    let issue = match asked {
        Some(key) => asked_issue(git, reads, key, &branch)?,
        None => match on_branch(reads, branch.clone())? {
            Ok(issue) => issue,
            Err(nothing) => return Ok(Outcome::Nothing(nothing)),
        },
    };
    let key = issue.key.clone();
    if !reads.catalog.unfinished().contains(&issue.status) {
        return Ok(Outcome::Nothing(Nothing::Finished { key }));
    }
    let base_branch = reads.base_branch(git, &issue)?;
    if branch == base_branch.name() {
        return Ok(Outcome::Nothing(Nothing::BaseBranch { branch }));
    }
    if let Planned::Unreadable(reason) = Planned::of(&issue) {
        return Err(PublishError::PlannedUnreadable { key, reason });
    }
    let me = checkout_id(git)?;
    let earlier = Published::of(&issue, now);
    if !take_over {
        if let Some(earlier) = earlier.snapshot()
            && earlier.handed_over.contains(&me)
        {
            return Ok(Outcome::Nothing(Nothing::HandedOver { key }));
        }
        if let Published::Current(earlier) = &earlier
            && earlier.checkout != me
        {
            return Err(PublishError::HeldElsewhere {
                key,
                left: SignedDuration::from_secs(earlier.valid_until.duration_since(now).as_secs()),
            });
        }
    }
    let base = Base::read(git, base_branch)?;
    let valid_until = now
        .checked_add(valid_for)
        .map_err(|_| PublishError::TooLong(valid_for))?;
    let observed = observe(git, &base, &key, &branch)?;
    issue_branch::record(reads.multica, &issue, &branch, &reads.repository)?;
    let unlisted = observed.unlisted;
    let earlier = earlier.snapshot();
    let snapshot = observed.snapshot(earlier, me, &base.commit, (now, valid_until), take_over);
    let (written, notices) = write(reads, &issue, snapshot, earlier, valid_for, now)?;
    Ok(match written {
        Written::Now(snapshot) => Outcome::Published {
            key,
            snapshot,
            notices,
            unlisted,
        },
        Written::Before(until) => Outcome::Unchanged {
            key,
            until,
            notices,
            unlisted,
        },
    })
}

/// Whether a publish wrote its snapshot.
enum Written {
    /// It wrote this one.
    Now(Snapshot),
    /// The issue's snapshot already said the same and holds until then, so it wrote nothing.
    Before(Timestamp),
}

/// Writes `snapshot` for `issue`, whose metadata holds `earlier`, unless that says the same and
/// holds for more than half of `valid_for` after `now`, bringing up to date the scope notices on
/// the issues it is compared with. When it is about to post a new notice, it writes the snapshot
/// naming that issue first, so that a notice posted and then not recorded is looked for.
fn write(
    reads: &mut Reads<'_>,
    issue: &Issue,
    mut snapshot: Snapshot,
    earlier: Option<&Snapshot>,
    valid_for: SignedDuration,
    now: Timestamp,
) -> Result<(Written, Notices), PublishError> {
    let others = reads.beside(issue)?;
    let mut stored = earlier.cloned();
    let intended = scope_notice::intend(issue, &mut snapshot, &others, now);
    if intended {
        let (written, json) = snapshot.clone().fitted()?;
        reads
            .multica
            .set_metadata(&issue.id, snapshot::KEY, &json)?;
        stored = Some(written);
    }
    let notices = scope_notice::compare(reads.multica, issue, &mut snapshot, &others, now);
    let (written, json) = snapshot.fitted()?;
    if let Some(stored) = stored
        && written.same_work(&stored)
        && !stored.wants_renewal(now, valid_for)
    {
        let written = if intended {
            Written::Now(stored)
        } else {
            Written::Before(stored.valid_until)
        };
        return Ok((written, notices));
    }
    reads
        .multica
        .set_metadata(&issue.id, snapshot::KEY, &json)?;
    Ok((Written::Now(written), notices))
}

/// Withdraws the scope notices `issue` keeps live on the issues it is compared with, recorded or
/// not, and then removes its snapshot. While a notice could not be withdrawn, the snapshot stays,
/// naming the issues it is on.
pub(crate) fn clear(
    reads: &mut Reads<'_>,
    issue: &Issue,
    now: Timestamp,
) -> Result<Outcome, PublishError> {
    let key = issue.key.clone();
    let published = Published::of(issue, now);
    let mut kept = published.snapshot().cloned();
    let (mut told, mut telling) = kept
        .as_ref()
        .map_or_default(|kept| (kept.told.clone(), kept.telling.clone()));
    let others = reads.beside(issue)?;
    let notices =
        scope_notice::withdraw_all(reads.multica, issue, &mut told, &mut telling, &others);
    if !notices.failed.is_empty() {
        if let Some(kept) = &mut kept {
            kept.told = told;
            kept.telling = telling;
            let (_, json) = kept.clone().fitted()?;
            reads
                .multica
                .set_metadata(&issue.id, snapshot::KEY, &json)?;
        }
        return Err(PublishError::Withdrawing {
            key,
            kept: kept.is_some(),
            failed: notices.failed,
        });
    }
    if published != Published::None {
        reads.multica.delete_metadata(&issue.id, snapshot::KEY)?;
    }
    Ok(Outcome::Cleared { key, notices })
}

/// What a checkout's work shows of itself: the paths it changed since its base commit, the scopes
/// its contract's command names for them, if it declares one, and how many paths that command was
/// not given, since their names hold a line break, which would make them read as two paths.
struct Observed {
    paths: Vec<String>,
    paths_shown: PathsShown,
    scopes: BTreeSet<Scope>,
    scopes_from: ScopesFrom,
    unlisted: usize,
}

impl Observed {
    /// The snapshot `me` publishes of this work on `base`, after `earlier`, from the first to the
    /// second of `holding`: each scope keeps when an earlier snapshot first named it, and the
    /// earlier holder joins the clones the issue was taken over from when `me` takes it over.
    fn snapshot(
        self,
        earlier: Option<&Snapshot>,
        me: CheckoutId,
        base: &CommitSha,
        holding: (Timestamp, Timestamp),
        take_over: bool,
    ) -> Snapshot {
        let (now, valid_until) = holding;
        Snapshot {
            handed_over: handed_over(earlier, &me, take_over),
            told: earlier.map_or_else(BTreeMap::new, |earlier| earlier.told.clone()),
            telling: earlier.map_or_else(BTreeMap::new, |earlier| earlier.telling.clone()),
            checkout: me,
            published_at: now,
            valid_until,
            base: base.clone(),
            scopes: self
                .scopes
                .into_iter()
                .map(|scope| {
                    let since = earlier
                        .and_then(|earlier| earlier.scopes.get(&scope))
                        .copied()
                        .unwrap_or(now);
                    (scope, since)
                })
                .collect(),
            scopes_from: self.scopes_from,
            paths_total: self.paths.len(),
            paths: match self.paths_shown {
                PathsShown::Listed => self.paths,
                PathsShown::Withheld => Vec::new(),
            },
            paths_shown: self.paths_shown,
        }
    }
}

/// What the checkout `git` shows of its work on `key` since `base`'s commit.
fn observe(git: &Git, base: &Base, key: &IssueKey, branch: &str) -> Result<Observed, PublishError> {
    let paths = git.changed_since(&base.commit)?;
    let listed: Vec<&str> = paths
        .iter()
        .map(String::as_str)
        .filter(|path| !path.contains(['\n', '\r']))
        .collect();
    let (scopes, scopes_from) = match base
        .contract
        .as_ref()
        .and_then(|contract| contract.scopes.as_ref())
    {
        Some(command) => (
            scopes_of(
                git,
                command,
                &Asked {
                    issue_key: key.as_ref(),
                    issue_branch: branch,
                    base_branch: base.branch.name(),
                },
                &base.commit,
                &listed,
            )?,
            ScopesFrom::Command,
        ),
        None => (BTreeSet::new(), ScopesFrom::NoCommand),
    };
    let paths_shown = match base
        .contract
        .as_ref()
        .map(|contract| contract.snapshot.paths)
    {
        Some(SnapshotPaths::Withheld) => PathsShown::Withheld,
        Some(SnapshotPaths::Listed) | None => PathsShown::Listed,
    };
    Ok(Observed {
        unlisted: paths.len() - listed.len(),
        paths,
        paths_shown,
        scopes,
        scopes_from,
    })
}

/// The clones the issue was taken over from once `me` publishes it after `earlier`: the earlier
/// holder joins them when `me` takes it over, and `me` leaves them.
fn handed_over(
    earlier: Option<&Snapshot>,
    me: &CheckoutId,
    take_over: bool,
) -> BTreeSet<CheckoutId> {
    let mut handed_over = earlier.map_or_else(BTreeSet::new, |earlier| earlier.handed_over.clone());
    if let Some(earlier) = earlier
        && take_over
        && earlier.checkout != *me
    {
        handed_over.insert(earlier.checkout.clone());
    }
    handed_over.remove(me);
    handed_over
}

/// Holds this worktree for one publish or work call, or `None` while another holds it. The lock
/// goes with the process, so a call that dies holds nothing.
pub(crate) fn hold(git: &Git) -> Result<Option<File>, PublishError> {
    let path = git.git_dir()?.join("steprail-publish.lock");
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(PublishError::Hold)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(PublishError::Hold(error)),
    }
}

/// This clone's id, made and kept in its git configuration the first time.
fn checkout_id(git: &Git) -> Result<CheckoutId, PublishError> {
    if let Some(kept) = git.local_config(CheckoutId::CONFIG)? {
        return Ok(CheckoutId::kept(kept));
    }
    let made = CheckoutId::new().map_err(PublishError::Id)?;
    git.set_local_config(CheckoutId::CONFIG, made.as_str())?;
    Ok(made)
}

/// The issue `key` names, which records `branch` in the repository, or no branch yet and may record
/// `branch`, which a publish that writes records for it. The checkout stays where it is.
fn asked_issue(
    git: &Git,
    reads: &mut Reads<'_>,
    key: &str,
    branch: &str,
) -> Result<Issue, PublishError> {
    let issue = reads.multica.issue(key)?;
    issue_branch::in_repository(&issue, &reads.repository)?;
    match issue_branch::recorded(&issue)? {
        Some(recorded) if recorded == branch => {
            issue_branch::sole(&issue, branch, &reads.recording)?;
            Ok(issue)
        }
        Some(recorded) => Err(BranchError::Differs {
            key: issue.key.clone(),
            recorded: recorded.to_owned(),
        }
        .into()),
        None => {
            let base_branch = reads.base_branch(git, &issue)?;
            issue_branch::claim(
                reads.multica,
                &reads.catalog,
                Some(&issue.id),
                branch,
                base_branch.name(),
                &reads.repository,
            )?;
            Ok(issue)
        }
    }
}

/// The scopes `command` names for the work `asked` describes since `base`, given the changed
/// `paths`, one to a line.
fn scopes_of(
    git: &Git,
    command: &ScopesCommand,
    asked: &Asked<'_>,
    base: &CommitSha,
    paths: &[&str],
) -> Result<BTreeSet<Scope>, ScopesUnread> {
    let mut run = Command::new("sh");
    run.arg("-c")
        .arg(command.run.as_ref())
        .current_dir(git.root())
        .env(PullRequestCommand::ISSUE_KEY_VARIABLE, asked.issue_key)
        .env(
            PullRequestCommand::ISSUE_BRANCH_VARIABLE,
            asked.issue_branch,
        )
        .env(PullRequestCommand::BASE_BRANCH_VARIABLE, asked.base_branch)
        .env(ScopesCommand::BASE_COMMIT_VARIABLE, base.to_string());
    let input = paths.iter().fold(String::new(), |mut input, path| {
        input.push_str(path);
        input.push('\n');
        input
    });
    let limit =
        Duration::try_from(command.timeout.duration()).expect("a timeout is a positive duration");
    match output_within(&mut run, Some(input.as_bytes()), limit).map_err(ScopesUnread::Spawn)? {
        Captured::TimedOut => Err(ScopesUnread::Failed {
            failed: Failed::TimedOut(command.timeout),
            output: String::new(),
        }),
        Captured::Exited(printed) if printed.status.success() => {
            let printed = String::from_utf8(printed.stdout)
                .map_err(|_| ScopesUnread::Invalid("what is not UTF-8".to_owned()))?;
            let mut scopes = BTreeSet::new();
            for line in printed.lines() {
                if let Some(scope) = Scope::of_line(line).map_err(ScopesUnread::Invalid)? {
                    scopes.insert(scope);
                }
            }
            match snapshot::unaccepted(&scopes, Some(command)) {
                Some((outside, prefixes)) => Err(ScopesUnread::Outside {
                    scopes: outside,
                    prefixes,
                }),
                None => Ok(scopes),
            }
        }
        Captured::Exited(printed) => {
            let mut written = printed.stdout;
            written.extend(printed.stderr);
            Err(ScopesUnread::Failed {
                failed: Failed::Exited(printed.status),
                output: output::tail(&written),
            })
        }
    }
}

/// How many changed paths the scopes command was not given, as a sentence after a publish's, or
/// nothing when it was given every one.
struct Unlisted(usize);

impl fmt::Display for Unlisted {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            0 => Ok(()),
            unlisted => write!(
                f,
                " {unlisted} changed paths have a line break in their names, so the scopes command, which reads one path to a line, was not given them."
            ),
        }
    }
}

/// Why there is nothing to publish, as a sentence after "Nothing to publish: ".
impl fmt::Display for Nothing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Detached => f.write_str("HEAD is on no branch."),
            Self::OtherBranch { expected, current } => {
                write!(f, "HEAD is on `{current}`, not on `{expected}`.")
            }
            Self::NoIssue { branch } => write!(
                f,
                "no issue records the branch `{branch}` in this repository. Publish with --issue <key> to record it for one."
            ),
            Self::SeveralFinished { branch, keys } => write!(
                f,
                "{} all record the branch `{branch}` and all are finished, so none of them is its issue. Publish with --issue <key> to name one.",
                keys.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::BaseBranch { branch } => write!(f, "`{branch}` is the base branch."),
            Self::Finished { key } => write!(f, "{key} is finished."),
            Self::HandedOver { key } => write!(
                f,
                "{key} was taken over from this checkout by another. Publish with --take-over to take it back."
            ),
            Self::Gone => {
                f.write_str("the worktree's directory is gone; `git worktree prune` forgets it.")
            }
        }
    }
}

/// As the person or the hook that called the publish reads it.
impl fmt::Display for InZone<'_, Outcome> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let notices = |notices| InZone {
            what: notices,
            zone: self.zone,
        };
        match self.what {
            Outcome::Busy => {
                f.write_str("Another publish holds this worktree, so this one published nothing.")
            }
            Outcome::Nothing(nothing) => write!(f, "Nothing to publish: {nothing}"),
            Outcome::Cleared { key, notices: told } => {
                write!(f, "Removed the snapshot of {key}.{}", notices(told))
            }
            Outcome::Planned { key, declared } => {
                let scopes = snapshot::quoted(declared.scopes.keys().map(Scope::as_str));
                match (declared.changed, declared.scopes.is_empty()) {
                    (true, false) => write!(f, "Declared the planned scopes of {key}: {scopes}."),
                    (true, true) => write!(f, "Removed the planned scopes of {key}."),
                    (false, false) => write!(
                        f,
                        "The planned scopes of {key} are unchanged: {scopes}; nothing was written."
                    ),
                    (false, true) => {
                        write!(f, "{key} declares no planned scopes; nothing was written.")
                    }
                }
            }
            Outcome::Unchanged {
                key,
                until,
                notices: told,
                unlisted,
            } => write!(
                f,
                "The snapshot of {key} is unchanged and holds until {}; nothing was written.{}{}",
                in_zone::time(*until, self.zone),
                Unlisted(*unlisted),
                notices(told)
            ),
            Outcome::Published {
                key,
                snapshot,
                notices: told,
                unlisted,
            } => {
                let paths = if snapshot.paths_shown == PathsShown::Withheld {
                    format!(
                        "{} changed paths, which the repository's contract keeps out of snapshots",
                        snapshot.paths_total
                    )
                } else if snapshot.paths.len() < snapshot.paths_total {
                    format!(
                        "{} changed paths, of which the first {} fit",
                        snapshot.paths_total,
                        snapshot.paths.len()
                    )
                } else {
                    format!("{} changed paths", snapshot.paths_total)
                };
                let scopes: Vec<String> = snapshot
                    .scopes
                    .keys()
                    .map(|scope| format!("`{scope}`"))
                    .collect();
                write!(
                    f,
                    "Published the snapshot of {key}: {paths}, {}; it holds until {}.{}{}",
                    match snapshot.scopes_from {
                        ScopesFrom::NoCommand => "no scopes, since the contract at its base commit declares no scopes command".to_owned(),
                        ScopesFrom::Command if scopes.is_empty() => "no scopes".to_owned(),
                        ScopesFrom::Command => format!("scopes {}", scopes.join(", ")),
                    },
                    in_zone::time(snapshot.valid_until, self.zone),
                    Unlisted(*unlisted),
                    notices(told)
                )
            }
        }
    }
}

/// One line for each worktree: its root, and what was done there or why it could not be.
impl fmt::Display for InZone<'_, WorktreeOutcomes> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (root, outcome) in &self.what.0 {
            match outcome {
                Ok(outcome) => writeln!(
                    f,
                    "{}: {}",
                    root.display(),
                    InZone {
                        what: outcome,
                        zone: self.zone
                    }
                )?,
                Err(error) => writeln!(f, "{}: {error}", root.display())?,
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    use super::*;

    /// A `multica` holding one issue, APP-12, with no project, whose metadata is the files
    /// `meta-<key>` beside it and whose status is `status` when that file is there. A listing
    /// filtered by a branch or a repository lists APP-12 when it records that one in a status the
    /// listing names, and adds what `branch-others` or `others` holds after a comma. A timeline is
    /// `timeline-<id>.json`, or none; a comment posted is saved in `posted-<n>` unless `refuse-post`
    /// is there, and one resolved leaves `resolved-<id>` unless `refuse-resolve` is there. Each call is appended to `calls`, and
    /// each metadata write to `writes` as its verb and key.
    const FAKE_MULTICA: &str = r#"#!/bin/sh
dir="$(dirname "$0")"
echo "$*" >> "$dir/calls"
meta() {
  sep=''
  printf '{'
  for file in "$dir"/meta-*; do
    [ -f "$file" ] || continue
    printf '%s"%s": "%s"' "$sep" "${file##*/meta-}" "$(sed 's/\\/\\\\/g; s/"/\\"/g' "$file")"
    sep=', '
  done
  printf '}'
}
issue() {
  printf '{"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "description": null, "status": "%s", "project_id": null, "metadata": %s}' "$(cat "$dir/status" 2>/dev/null || echo todo)" "$(meta)"
}
case "$1 $2" in
  "issue list")
    branch="\"steprail.branch=\"\"$(cat "$dir/meta-steprail.branch" 2>/dev/null)\"\"\""
    repository="\"steprail.repository=\"\"$(cat "$dir/meta-steprail.repository" 2>/dev/null)\"\"\""
    statuses=''
    previous=''
    for arg in "$@"; do [ "$previous" = --status ] && statuses=",$arg,"; previous="$arg"; done
    case "$statuses" in
      *",$(cat "$dir/status" 2>/dev/null || echo todo),"*) listed="$(issue)" ;;
      *) listed='' ;;
    esac
    listing() { rest="$(cat "$dir/$1" 2>/dev/null)"; [ -n "$listed" ] || rest="${rest#, }"; printf '{"issues": [%s%s], "has_more": false}' "$listed" "$rest"; }
    case "$*" in
      *"$branch"*) listing branch-others ;;
      *"$repository"*) listing others ;;
      *) printf '{"issues": [], "has_more": false}' ;;
    esac ;;
  "issue timeline") cat "$dir/timeline-$3.json" 2>/dev/null || echo '[]' ;;
  "issue comment")
    case "$3" in
      add)
        [ -f "$dir/refuse-post" ] && { echo "refused" >&2; exit 1; }
        n=$(( $(ls "$dir" | grep -c '^posted-') + 1 ))
        cat > "$dir/posted-$n"
        printf '{"id": "c-%s", "revision": 1}' "$n" ;;
      resolve)
        [ -f "$dir/refuse-resolve" ] && { echo "refused" >&2; exit 1; }
        : > "$dir/resolved-$4"
        printf '{"id": "%s"}' "$4" ;;
      *) echo "unexpected: $*" >&2; exit 1 ;;
    esac ;;
  "issue get") issue ;;
  "issue-status list") printf '%s' '[{"key": "todo", "category": "todo"}, {"key": "done", "category": "done"}]' ;;
  "issue metadata")
    echo "$3 $6" >> "$dir/writes"
    case "$3" in
      set) printf '%s' "$8" > "$dir/meta-$6" ;;
      delete) rm -f "$dir/meta-$6" ;;
    esac ;;
  *) echo "unexpected: $*" >&2; exit 1 ;;
esac
"#;

    /// The scopes command of the contract: `area:<directory>` for each path under `src/`.
    const CONTRACT: &str = "version = 0\n[scopes]\nrun = \"sed -n 's|^src/\\\\([a-z]*\\\\)/.*|area:\\\\1|p' | sort -u\"\n";

    fn git(dir: &Path, args: &[&str]) {
        let output = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
    }

    /// A checkout on `steprail/APP-12`, which APP-12 records in its repository, cloned from a
    /// remote whose `main` holds `contract`, and the fake `multica` beside it.
    fn checkout(root: &Path, contract: &str) -> (PathBuf, Git, Multica) {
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
        git(root, &["clone", "--quiet", "remote.git", "work"]);
        let work = root.join("work");
        fs::write(work.join("steprail.toml"), contract).unwrap();
        git(&work, &["add", "--all"]);
        git(
            &work,
            &[
                "-c",
                "user.name=Someone",
                "-c",
                "user.email=someone@example.com",
                "commit",
                "--quiet",
                "--message",
                "start",
            ],
        );
        git(&work, &["push", "--quiet", "origin", "main"]);
        git(&work, &["remote", "set-head", "origin", "--auto"]);
        git(&work, &["switch", "--quiet", "--create", "steprail/APP-12"]);
        let checkout = Git::discover(&work).unwrap();
        fs::write(root.join("meta-steprail.branch"), "steprail/APP-12").unwrap();
        fs::write(
            root.join("meta-steprail.repository"),
            checkout.repository().unwrap().as_str(),
        )
        .unwrap();
        let multica = root.join("multica");
        fs::write(&multica, FAKE_MULTICA).unwrap();
        fs::set_permissions(&multica, fs::Permissions::from_mode(0o755)).unwrap();
        (work, checkout, Multica::new(multica))
    }

    fn at(minutes: i64) -> Timestamp {
        "2026-12-04T10:00:00Z".parse::<Timestamp>().unwrap() + SignedDuration::from_mins(minutes)
    }

    fn work(take_over: bool) -> Publishing {
        Publishing::Work {
            valid_for: SignedDuration::from_mins(20),
            issue: None,
            take_over,
        }
    }

    fn clearing(issue: Option<&str>) -> Publishing {
        Publishing::Clear {
            issue: issue.map(str::to_owned),
        }
    }

    fn published(root: &Path) -> Snapshot {
        serde_json::from_str(&fs::read_to_string(root.join("meta-steprail.snapshot")).unwrap())
            .unwrap()
    }

    fn writes(root: &Path) -> String {
        fs::read_to_string(root.join("writes")).unwrap_or_default()
    }

    #[test]
    fn a_publish_writes_what_changed_renews_at_half_its_life_and_keeps_when_a_scope_was_first_named()
     {
        let root = tempfile::tempdir().unwrap();
        let (work_tree, checkout, multica) = checkout(root.path(), CONTRACT);
        fs::create_dir_all(work_tree.join("src/orders")).unwrap();
        fs::write(work_tree.join("src/orders/create.rs"), "fn create() {}").unwrap();

        let outcome = publish(&checkout, &multica, &work(false), None, at(0)).unwrap();
        assert!(matches!(outcome, Outcome::Published { .. }), "{outcome:?}");
        let first = published(root.path());
        assert_eq!(first.paths, ["src/orders/create.rs"]);
        assert_eq!(first.valid_until, at(20));
        let orders = Scope::of_line("area:orders").unwrap().unwrap();
        assert_eq!(first.scopes.get(&orders), Some(&at(0)));
        assert_eq!(writes(root.path()), "set steprail.snapshot\n");

        assert!(matches!(
            publish(&checkout, &multica, &work(false), None, at(1)).unwrap(),
            Outcome::Unchanged { .. }
        ));
        assert_eq!(writes(root.path()), "set steprail.snapshot\n");

        fs::create_dir_all(work_tree.join("src/billing")).unwrap();
        fs::write(work_tree.join("src/billing/charge.rs"), "fn charge() {}").unwrap();
        publish(&checkout, &multica, &work(false), None, at(2)).unwrap();
        let second = published(root.path());
        let billing = Scope::of_line("area:billing").unwrap().unwrap();
        assert_eq!(
            (second.scopes.get(&orders), second.scopes.get(&billing)),
            (Some(&at(0)), Some(&at(2)))
        );

        assert!(matches!(
            publish(&checkout, &multica, &work(false), None, at(12)).unwrap(),
            Outcome::Unchanged { .. }
        ));
        assert!(matches!(
            publish(&checkout, &multica, &work(false), None, at(13)).unwrap(),
            Outcome::Published { .. }
        ));
        assert_eq!(published(root.path()).valid_until, at(33));

        fs::remove_dir_all(work_tree.join("src/orders")).unwrap();
        publish(&checkout, &multica, &work(false), None, at(14)).unwrap();
        assert_eq!(published(root.path()).scopes.get(&orders), None);
        fs::create_dir_all(work_tree.join("src/orders")).unwrap();
        fs::write(work_tree.join("src/orders/create.rs"), "fn create() {}").unwrap();
        publish(&checkout, &multica, &work(false), None, at(15)).unwrap();
        assert_eq!(published(root.path()).scopes.get(&orders), Some(&at(15)));
    }

    #[test]
    fn a_snapshot_tells_scopes_no_command_could_name_from_scopes_a_command_did_not_name() {
        let root = tempfile::tempdir().unwrap();
        let (work_tree, undeclared, multica) = checkout(root.path(), "version = 0\n");
        fs::write(work_tree.join("form.txt"), "form").unwrap();

        let outcome = publish(&undeclared, &multica, &work(false), None, at(0)).unwrap();
        assert!(
            said(&outcome).contains(
                "no scopes, since the contract at its base commit declares no scopes command"
            ),
            "{outcome:?}"
        );
        assert_eq!(published(root.path()).scopes_from, ScopesFrom::NoCommand);
        assert!(
            fs::read_to_string(root.path().join("meta-steprail.snapshot"))
                .unwrap()
                .contains(r#""scopes_from":"no_command""#)
        );

        let root = tempfile::tempdir().unwrap();
        let (work_tree, declared, multica) =
            checkout(root.path(), "version = 0\n[scopes]\nrun = \"true\"\n");
        fs::write(work_tree.join("form.txt"), "form").unwrap();
        publish(&declared, &multica, &work(false), None, at(0)).unwrap();
        let snapshot = published(root.path());
        assert_eq!(
            (snapshot.scopes.len(), snapshot.scopes_from),
            (0, ScopesFrom::Command)
        );
        assert!(
            !fs::read_to_string(root.path().join("meta-steprail.snapshot"))
                .unwrap()
                .contains("scopes_from"),
            "the common case adds nothing to the metadata"
        );
    }

    #[test]
    fn a_contract_that_withholds_paths_publishes_their_count_and_scopes_alone() {
        let root = tempfile::tempdir().unwrap();
        let (work_tree, checkout, multica) = checkout(
            root.path(),
            &format!("{CONTRACT}[snapshot]\npaths = \"withheld\"\n"),
        );
        fs::create_dir_all(work_tree.join("src/orders")).unwrap();
        fs::write(work_tree.join("src/orders/create.rs"), "fn create() {}").unwrap();
        fs::write(work_tree.join("customer-acme.md"), "notes").unwrap();

        let outcome = publish(&checkout, &multica, &work(false), None, at(0)).unwrap();
        assert!(
            said(&outcome).contains(
                "2 changed paths, which the repository's contract keeps out of snapshots, scopes `area:orders`"
            ),
            "{outcome:?}"
        );
        let snapshot = published(root.path());
        assert_eq!(
            (
                snapshot.paths.len(),
                snapshot.paths_total,
                snapshot.paths_shown
            ),
            (0, 2, PathsShown::Withheld)
        );
        let written = fs::read_to_string(root.path().join("meta-steprail.snapshot")).unwrap();
        assert!(!written.contains("customer-acme"), "{written}");
    }

    #[test]
    fn a_path_whose_name_holds_a_line_break_is_published_but_not_given_to_the_scopes_command() {
        let root = tempfile::tempdir().unwrap();
        let (work_tree, checkout, multica) = checkout(root.path(), CONTRACT);
        fs::create_dir_all(work_tree.join("src/orders")).unwrap();
        fs::write(work_tree.join("src/orders/create.rs"), "fn create() {}").unwrap();
        // A folder whose name ends in a line break and `src`: read one path to a line, the path
        // inside it would be taken for `src/payments/refund.rs`.
        let broken = "draft-note\nsrc/payments/refund.rs";
        fs::create_dir_all(work_tree.join("draft-note\nsrc/payments")).unwrap();
        fs::write(work_tree.join(broken), "notes").unwrap();

        let outcome = publish(&checkout, &multica, &work(false), None, at(0)).unwrap();
        assert!(
            said(&outcome).contains(
                "1 changed paths have a line break in their names, so the scopes command, which reads one path to a line, was not given them."
            ),
            "{outcome:?}"
        );
        let snapshot = published(root.path());
        assert_eq!(snapshot.paths, [broken, "src/orders/create.rs"]);
        let scopes: Vec<String> = snapshot.scopes.keys().map(ToString::to_string).collect();
        assert_eq!(scopes, ["area:orders"]);
    }

    #[test]
    fn one_checkout_publishes_an_issue_until_another_takes_it_over() {
        let root = tempfile::tempdir().unwrap();
        let (work_tree, checkout, multica) = checkout(root.path(), "version = 0\n");
        let be = |id: &str| git(&work_tree, &["config", "--local", CheckoutId::CONFIG, id]);
        be("laptop");
        publish(&checkout, &multica, &work(false), None, at(0)).unwrap();

        be("desktop");
        let Err(held @ PublishError::HeldElsewhere { .. }) =
            publish(&checkout, &multica, &work(false), None, at(1))
        else {
            panic!("a checkout published over another's snapshot that still holds");
        };
        assert!(
            held.to_string().starts_with(
                "APP-12 is published from another checkout, whose snapshot holds for 19m more;"
            ),
            "{held}"
        );
        publish(&checkout, &multica, &work(true), None, at(1)).unwrap();
        let taken = published(root.path());
        assert_eq!(taken.checkout.as_str(), "desktop");
        assert_eq!(
            taken
                .handed_over
                .iter()
                .map(CheckoutId::as_str)
                .collect::<Vec<_>>(),
            ["laptop"]
        );

        be("laptop");
        for later in [2, 60] {
            assert!(matches!(
                publish(&checkout, &multica, &work(false), None, at(later)).unwrap(),
                Outcome::Nothing(Nothing::HandedOver { .. })
            ));
        }
        publish(&checkout, &multica, &work(true), None, at(61)).unwrap();
        let back = published(root.path());
        assert_eq!(
            (
                back.checkout.as_str(),
                back.handed_over
                    .iter()
                    .map(CheckoutId::as_str)
                    .collect::<Vec<_>>()
            ),
            ("laptop", vec!["desktop"])
        );

        assert!(matches!(
            publish(&checkout, &multica, &clearing(None), None, at(62)).unwrap(),
            Outcome::Cleared { .. }
        ));
        assert!(!root.path().join("meta-steprail.snapshot").exists());
        be("desktop");
        publish(&checkout, &multica, &work(false), None, at(63)).unwrap();
        assert_eq!(published(root.path()).checkout.as_str(), "desktop");
    }

    #[test]
    fn a_checkout_with_nothing_to_publish_says_why_and_a_failing_scopes_command_writes_nothing() {
        let root = tempfile::tempdir().unwrap();
        let (work_tree, checkout, multica) = checkout(
            root.path(),
            "version = 0\n[scopes]\nrun = \"echo broken >&2; exit 3\"\n",
        );
        let Err(PublishError::Scopes(ScopesUnread::Failed { output, .. })) =
            publish(&checkout, &multica, &work(false), None, at(0))
        else {
            panic!("a failing scopes command published");
        };
        assert_eq!(output, "broken\n");
        assert_eq!(writes(root.path()), "");

        fs::write(root.path().join("status"), "done").unwrap();
        assert!(matches!(
            publish(&checkout, &multica, &work(false), None, at(0)).unwrap(),
            Outcome::Nothing(Nothing::Finished { .. })
        ));
        git(
            &work_tree,
            &["switch", "--quiet", "--create", "worktree-other"],
        );
        assert!(matches!(
            publish(&checkout, &multica, &work(false), None, at(0)).unwrap(),
            Outcome::Nothing(Nothing::NoIssue { .. })
        ));
        git(&work_tree, &["switch", "--quiet", "--detach"]);
        assert!(matches!(
            publish(&checkout, &multica, &work(false), None, at(0)).unwrap(),
            Outcome::Nothing(Nothing::Detached)
        ));
        assert_eq!(writes(root.path()), "");
    }

    #[test]
    fn scopes_outside_the_prefixes_of_the_base_commit_write_nothing_however_the_branch_widens_them()
    {
        let root = tempfile::tempdir().unwrap();
        let (work_tree, checkout, multica) = checkout(
            root.path(),
            &format!("{CONTRACT}prefixes = [\"area:orders\"]\n"),
        );
        fs::remove_file(root.path().join("meta-steprail.branch")).unwrap();
        fs::remove_file(root.path().join("meta-steprail.repository")).unwrap();
        git(
            &work_tree,
            &["switch", "--quiet", "--create", "plan/sign-in"],
        );
        fs::create_dir_all(work_tree.join("src/billing")).unwrap();
        fs::write(work_tree.join("src/billing/charge.rs"), "fn charge() {}").unwrap();
        fs::write(
            work_tree.join("steprail.toml"),
            format!("{CONTRACT}prefixes = [\"area:\"]\n"),
        )
        .unwrap();
        let binding = Publishing::Work {
            valid_for: SignedDuration::from_mins(20),
            issue: Some("APP-12".to_owned()),
            take_over: false,
        };
        let Err(refused @ PublishError::Scopes(ScopesUnread::Outside { .. })) =
            publish(&checkout, &multica, &binding, None, at(0))
        else {
            panic!("a scope outside the prefixes was published");
        };
        assert_eq!(
            refused.to_string(),
            "the scopes command printed `area:billing`, which the contract at the base commit does not accept: a scope must begin with one of `area:orders`"
        );
        assert_eq!(writes(root.path()), "");

        fs::remove_file(work_tree.join("src/billing/charge.rs")).unwrap();
        fs::create_dir_all(work_tree.join("src/orders")).unwrap();
        fs::write(work_tree.join("src/orders/create.rs"), "fn create() {}").unwrap();
        publish(&checkout, &multica, &binding, None, at(1)).unwrap();
        assert_eq!(
            writes(root.path()),
            "set steprail.repository\nset steprail.branch\nset steprail.snapshot\n"
        );
        assert_eq!(
            published(root.path())
                .scopes
                .keys()
                .map(Scope::as_str)
                .collect::<Vec<_>>(),
            ["area:orders"]
        );
    }

    #[test]
    fn clear_takes_its_issue_from_any_checkout_of_its_repository_and_once_it_is_finished_too() {
        let root = tempfile::tempdir().unwrap();
        let (work_tree, checkout, multica) = checkout(root.path(), CONTRACT);
        let snapshot = root.path().join("meta-steprail.snapshot");

        publish(&checkout, &multica, &work(false), None, at(0)).unwrap();
        fs::write(root.path().join("status"), "done").unwrap();
        assert!(matches!(
            publish(&checkout, &multica, &clearing(None), None, at(1)).unwrap(),
            Outcome::Cleared { .. }
        ));
        assert!(!snapshot.exists());

        fs::write(root.path().join("status"), "todo").unwrap();
        publish(&checkout, &multica, &work(false), None, at(2)).unwrap();
        fs::write(root.path().join("status"), "done").unwrap();
        git(&work_tree, &["switch", "--quiet", "--detach", "main"]);
        let Outcome::Cleared { key, .. } =
            publish(&checkout, &multica, &clearing(Some("APP-12")), None, at(3)).unwrap()
        else {
            panic!("the snapshot of a finished issue named from another branch stayed");
        };
        assert_eq!(key.as_ref(), "APP-12");
        assert!(!snapshot.exists());

        fs::write(
            root.path().join("meta-steprail.repository"),
            "example.com/other",
        )
        .unwrap();
        assert!(matches!(
            publish(&checkout, &multica, &clearing(Some("APP-12")), None, at(4)),
            Err(PublishError::Branch(BranchError::OtherRepository { .. }))
        ));
    }

    #[test]
    fn planned_scopes_are_declared_by_key_from_any_checkout_and_write_no_snapshot() {
        let root = tempfile::tempdir().unwrap();
        let (work_tree, checkout, multica) =
            checkout(root.path(), &format!("{CONTRACT}prefixes = [\"area:\"]\n"));
        let planning = |issue: Option<&str>, scopes: &[&str]| Publishing::Planned {
            issue: issue.map(str::to_owned),
            scopes: scopes.iter().map(|scope| (*scope).to_owned()).collect(),
        };
        git(&work_tree, &["switch", "--quiet", "--detach", "main"]);

        let declared = publish(
            &checkout,
            &multica,
            &planning(Some("APP-12"), &["area:orders", "area:billing"]),
            None,
            at(0),
        )
        .unwrap();
        assert_eq!(
            said(&declared),
            "Declared the planned scopes of APP-12: `area:billing`, `area:orders`."
        );
        let report =
            serde_json::to_value(WorktreeOutcomes::one(work_tree.clone(), Ok(declared)).report())
                .unwrap();
        assert_eq!(
            report["worktrees"][0],
            serde_json::json!({"root": work_tree.display().to_string(), "outcome": "planned",
                "issue": "APP-12", "scopes": ["area:billing", "area:orders"], "changed": true})
        );
        assert_eq!(writes(root.path()), "set steprail.planned_scopes\n");

        let again = publish(
            &checkout,
            &multica,
            &planning(Some("APP-12"), &["area:billing", "area:orders"]),
            None,
            at(1),
        )
        .unwrap();
        assert!(matches!(again, Outcome::Planned { ref declared, .. } if !declared.changed));
        assert!(matches!(
            publish(
                &checkout,
                &multica,
                &planning(Some("APP-12"), &["api:orders"]),
                None,
                at(2)
            ),
            Err(PublishError::Planned(DeclareError::Outside { .. }))
        ));
        assert_eq!(writes(root.path()), "set steprail.planned_scopes\n");

        git(&work_tree, &["switch", "--quiet", "steprail/APP-12"]);
        let removed = publish(&checkout, &multica, &planning(None, &[]), None, at(3)).unwrap();
        assert_eq!(said(&removed), "Removed the planned scopes of APP-12.");
        assert_eq!(
            writes(root.path()),
            "set steprail.planned_scopes\ndelete steprail.planned_scopes\n"
        );
        assert!(!root.path().join("meta-steprail.snapshot").exists());

        fs::write(root.path().join("status"), "done").unwrap();
        assert!(matches!(
            publish(
                &checkout,
                &multica,
                &planning(Some("APP-12"), &["area:x"]),
                None,
                at(4)
            )
            .unwrap(),
            Outcome::Nothing(Nothing::Finished { .. })
        ));
    }

    #[test]
    fn a_publish_whose_own_planned_scopes_cannot_be_read_writes_nothing() {
        let root = tempfile::tempdir().unwrap();
        let (_work_tree, checkout, multica) = checkout(root.path(), CONTRACT);
        fs::write(root.path().join("meta-steprail.planned_scopes"), "[1]").unwrap();
        assert!(matches!(
            publish(&checkout, &multica, &work(false), None, at(0)),
            Err(PublishError::PlannedUnreadable { .. })
        ));
        assert_eq!(writes(root.path()), "");
    }

    #[test]
    fn the_scopes_command_is_given_the_base_commit_the_snapshot_records() {
        let root = tempfile::tempdir().unwrap();
        let (_work_tree, checkout, multica) = checkout(
            root.path(),
            "version = 0\n[scopes]\nrun = \"echo base:$STEPRAIL_BASE_COMMIT\"\n",
        );
        publish(&checkout, &multica, &work(false), None, at(0)).unwrap();
        let snapshot = published(root.path());
        let scopes: Vec<&str> = snapshot.scopes.keys().map(Scope::as_str).collect();
        assert_eq!(scopes, [format!("base:{}", snapshot.base)]);
    }

    #[test]
    fn a_branch_used_again_after_its_issues_ended_is_published_on_none_of_them_but_by_key() {
        let root = tempfile::tempdir().unwrap();
        let (_work_tree, checkout, multica) = checkout(root.path(), "version = 0\n");
        fs::write(root.path().join("status"), "done").unwrap();
        let later = serde_json::json!({"id": "issue-15", "identifier": "APP-15", "number": 15,
        "title": "Sign-in again", "description": null, "status": "cancelled", "project_id": null,
        "metadata": {
            "steprail.branch": fs::read_to_string(root.path().join("meta-steprail.branch")).unwrap(),
            "steprail.repository": fs::read_to_string(root.path().join("meta-steprail.repository")).unwrap(),
        }});
        fs::write(root.path().join("branch-others"), format!(", {later}")).unwrap();

        let several = |publishing: &Publishing| {
            let Outcome::Nothing(Nothing::SeveralFinished { keys, .. }) =
                publish(&checkout, &multica, publishing, None, at(0)).unwrap()
            else {
                panic!("a publish chose one of the finished issues the branch records");
            };
            keys
        };
        let planning = Publishing::Planned {
            issue: None,
            scopes: vec!["api:orders".to_owned()],
        };
        for publishing in [work(false), planning, clearing(None)] {
            assert_eq!(
                several(&publishing),
                [IssueKey::from("APP-12"), IssueKey::from("APP-15")]
            );
        }
        assert_eq!(writes(root.path()), "");
        assert!(matches!(
            publish(&checkout, &multica, &clearing(Some("APP-12")), None, at(0)).unwrap(),
            Outcome::Cleared { .. }
        ));
    }

    #[test]
    fn a_publish_naming_an_issue_whose_branch_another_unfinished_issue_records_writes_nothing() {
        let root = tempfile::tempdir().unwrap();
        let (_work_tree, checkout, multica) = checkout(root.path(), CONTRACT);
        let repository = fs::read_to_string(root.path().join("meta-steprail.repository")).unwrap();
        let other = serde_json::json!({"id": "issue-20", "identifier": "APP-20", "number": 20, "title": "Other",
            "description": null, "status": "todo", "project_id": null,
            "metadata": {"steprail.branch": "steprail/APP-12", "steprail.repository": repository}});
        fs::write(root.path().join("others"), format!(", {other}")).unwrap();
        let naming = Publishing::Work {
            valid_for: SignedDuration::from_mins(20),
            issue: Some("APP-12".to_owned()),
            take_over: false,
        };
        assert!(matches!(
            publish(&checkout, &multica, &naming, None, at(0)),
            Err(PublishError::Branch(BranchError::Shared { .. }))
        ));
        assert_eq!(writes(root.path()), "");
    }

    #[test]
    fn a_publish_records_the_branch_it_is_on_for_the_issue_it_names_without_moving() {
        let root = tempfile::tempdir().unwrap();
        let (work_tree, checkout, multica) = checkout(root.path(), "version = 0\n");
        fs::remove_file(root.path().join("meta-steprail.branch")).unwrap();
        fs::remove_file(root.path().join("meta-steprail.repository")).unwrap();
        git(
            &work_tree,
            &["switch", "--quiet", "--create", "plan/sign-in"],
        );
        let binding = Publishing::Work {
            valid_for: SignedDuration::from_mins(20),
            issue: Some("APP-12".to_owned()),
            take_over: false,
        };
        publish(&checkout, &multica, &binding, None, at(0)).unwrap();
        assert_eq!(
            writes(root.path()),
            "set steprail.repository\nset steprail.branch\nset steprail.snapshot\n"
        );
        assert_eq!(
            fs::read_to_string(root.path().join("meta-steprail.branch")).unwrap(),
            "plan/sign-in"
        );
        assert_eq!(
            checkout.current_branch().unwrap().as_deref(),
            Some("plan/sign-in")
        );
        assert!(matches!(
            publish(&checkout, &multica, &work(false), None, at(1)).unwrap(),
            Outcome::Unchanged { .. }
        ));

        git(&work_tree, &["switch", "--quiet", "--create", "plan/other"]);
        assert!(matches!(
            publish(&checkout, &multica, &binding, None, at(2)),
            Err(PublishError::Branch(BranchError::Differs { .. }))
        ));
    }

    #[test]
    fn a_publish_expecting_a_branch_writes_nothing_while_the_checkout_is_on_another_or_none() {
        let root = tempfile::tempdir().unwrap();
        let (work_tree, checkout, multica) = checkout(root.path(), CONTRACT);
        let expected = Some("steprail/APP-12");
        assert!(matches!(
            publish(&checkout, &multica, &work(false), expected, at(0)).unwrap(),
            Outcome::Published { .. }
        ));
        let written = writes(root.path());

        git(&work_tree, &["switch", "--quiet", "--create", "plan/other"]);
        let naming = Publishing::Work {
            valid_for: SignedDuration::from_mins(20),
            issue: Some("APP-12".to_owned()),
            take_over: false,
        };
        let planning = Publishing::Planned {
            issue: Some("APP-12".to_owned()),
            scopes: vec!["area:orders".to_owned()],
        };
        for publishing in [
            work(false),
            naming,
            planning,
            clearing(None),
            clearing(Some("APP-12")),
        ] {
            let outcome = publish(&checkout, &multica, &publishing, expected, at(1)).unwrap();
            assert_eq!(
                said(&outcome),
                "Nothing to publish: HEAD is on `plan/other`, not on `steprail/APP-12`.",
                "{publishing:?}"
            );
        }
        let outcomes = WorktreeOutcomes::one(
            work_tree.clone(),
            publish(&checkout, &multica, &work(false), expected, at(1)),
        );
        assert_eq!(
            reported(&outcomes, "work"),
            serde_json::json!({"outcome": "skipped", "reason": "other_branch",
                "expected": "steprail/APP-12", "current": "plan/other"})
        );

        git(&work_tree, &["switch", "--quiet", "--detach"]);
        assert!(matches!(
            publish(
                &checkout,
                &multica,
                &clearing(Some("APP-12")),
                expected,
                at(2)
            )
            .unwrap(),
            Outcome::Nothing(Nothing::Detached)
        ));
        assert_eq!(writes(root.path()), written);
    }

    /// What `outcome` says, its times in UTC.
    fn said(outcome: &Outcome) -> String {
        InZone {
            what: outcome,
            zone: &jiff::tz::TimeZone::UTC,
        }
        .to_string()
    }

    /// What publishing the worktree named `name` among `outcomes` did, as its sentence or, when it
    /// could not be published, why.
    fn in_worktree(outcomes: &WorktreeOutcomes, name: &str) -> String {
        let (_, outcome) = outcomes
            .0
            .iter()
            .find(|(root, _)| root.file_name() == Some(name.as_ref()))
            .unwrap();
        match outcome {
            Ok(outcome) => said(outcome),
            Err(error) => format!("refused: {error}"),
        }
    }

    /// What the publish report of `outcomes` says of the worktree named `name`, without its root.
    fn reported(outcomes: &WorktreeOutcomes, name: &str) -> serde_json::Value {
        let report = serde_json::to_value(outcomes.report()).unwrap();
        assert_eq!(report["version"], 1);
        let mut found = report["worktrees"]
            .as_array()
            .unwrap()
            .iter()
            .find(|worktree| {
                worktree["root"]
                    .as_str()
                    .unwrap()
                    .ends_with(&format!("/{name}"))
            })
            .unwrap()
            .clone();
        found.as_object_mut().unwrap().remove("root");
        found
    }

    #[test]
    fn publishing_every_worktree_reads_what_they_share_once_and_passes_over_what_it_cannot_publish()
    {
        let root = tempfile::tempdir().unwrap();
        let (work_tree, checkout, multica) = checkout(root.path(), "version = 0\n");
        let add = |name: &str, how: &[&str]| {
            let path = root.path().join(name);
            let mut args = vec!["worktree", "add", "--quiet"];
            args.extend(how);
            args.push(path.to_str().unwrap());
            git(&work_tree, &args);
            path
        };
        let other = add("other", &["-b", "plan/other"]);
        add("detached", &["--detach"]);
        fs::remove_dir_all(add("gone", &["-b", "plan/gone"])).unwrap();
        fs::remove_file(add("broken", &["-b", "plan/broken"]).join(".git")).unwrap();
        fs::write(work_tree.join("form.txt"), "my form").unwrap();
        let calls = || fs::read_to_string(root.path().join("calls")).unwrap();

        let first = publish_all(&checkout, &multica, SignedDuration::from_mins(20), at(0)).unwrap();
        assert_eq!(first.failed(), 1, "{first:?}");
        let no_notices = serde_json::json!({"sharing": [], "done": [], "failed": []});
        assert_eq!(
            reported(&first, "work"),
            serde_json::json!({"outcome": "published", "issue": "APP-12",
                "valid_until": "2026-12-04T10:20:00Z",
                "paths": {"shown": "listed", "total": 1, "listed": 1},
                "scopes": {"from": "no_command"}, "paths_with_line_breaks": 0,
                "notices": no_notices})
        );
        assert_eq!(
            ["other", "detached", "gone"].map(|name| reported(&first, name)),
            [
                serde_json::json!({"outcome": "skipped", "reason": "no_issue", "branch": "plan/other"}),
                serde_json::json!({"outcome": "skipped", "reason": "detached"}),
                serde_json::json!({"outcome": "skipped", "reason": "gone"}),
            ]
        );
        assert_eq!(reported(&first, "broken")["outcome"], "failed");
        assert!(reported(&first, "broken")["error"].is_string());
        assert!(
            in_worktree(&first, "work").starts_with("Published the snapshot of APP-12"),
            "{first:?}"
        );
        assert!(
            in_worktree(&first, "other").contains("no issue records the branch `plan/other`"),
            "{first:?}"
        );
        assert!(
            in_worktree(&first, "detached").contains("HEAD is on no branch"),
            "{first:?}"
        );
        assert!(
            in_worktree(&first, "gone").contains("directory is gone"),
            "{first:?}"
        );
        assert!(
            in_worktree(&first, "broken").starts_with("refused: "),
            "{first:?}"
        );
        assert_eq!(published(root.path()).paths, ["form.txt"]);
        let asked = calls();
        assert!(
            asked.lines().count() == 4
                && asked.matches("issue-status list").count() == 1
                && asked.matches("steprail.repository=").count() == 1
                && asked.matches("steprail.branch=").count() == 1
                && asked.contains("plan/other"),
            "{asked}"
        );

        let held = File::create(
            Git::discover(&other)
                .unwrap()
                .git_dir()
                .unwrap()
                .join("steprail-publish.lock"),
        )
        .unwrap();
        held.try_lock().unwrap();
        let second =
            publish_all(&checkout, &multica, SignedDuration::from_mins(20), at(1)).unwrap();
        assert!(
            in_worktree(&second, "work").starts_with("The snapshot of APP-12 is unchanged"),
            "{second:?}"
        );
        assert!(
            in_worktree(&second, "other").starts_with("Another publish holds this worktree"),
            "{second:?}"
        );
        assert_eq!(
            reported(&second, "other"),
            serde_json::json!({"outcome": "skipped", "reason": "busy"})
        );
        assert_eq!(
            reported(&second, "work"),
            serde_json::json!({"outcome": "unchanged", "issue": "APP-12",
                "valid_until": "2026-12-04T10:20:00Z", "paths_with_line_breaks": 0,
                "notices": no_notices})
        );
        assert_eq!(calls().lines().count(), 6, "{}", calls());
    }

    /// Lists APP-20 among the unfinished issues recording the repository, with a snapshot that
    /// holds and names `scopes` when there are any.
    fn other_issue(root: &Path, scopes: Option<&str>) {
        other_issue_under(root, scopes, None);
    }

    /// Lists APP-20 as [`other_issue`] does, as a sub-issue of `parent` when one is given.
    fn other_issue_under(root: &Path, scopes: Option<&str>, parent: Option<&str>) {
        let metadata = scopes.map_or_else(
            || serde_json::json!({}),
            |scopes| {
                let snapshot = serde_json::json!({
                    "checkout": "c9", "published_at": "2026-12-04T09:00:00Z",
                    "valid_until": "2999-01-01T00:00:00Z", "base": "b".repeat(40),
                    "scopes": {scopes: "2026-12-04T09:00:00Z"}, "paths": [], "paths_total": 0,
                });
                serde_json::json!({"steprail.snapshot": snapshot.to_string()})
            },
        );
        let issue = serde_json::json!({"id": "issue-20", "identifier": "APP-20", "number": 20, "title": "Orders",
            "description": null, "status": "todo", "project_id": null, "parent_issue_id": parent, "metadata": metadata});
        fs::write(root.join("others"), format!(", {issue}")).unwrap();
    }

    #[test]
    fn a_publish_writes_whom_it_sets_out_to_tell_before_it_posts_so_a_lost_notice_is_looked_for() {
        let root = tempfile::tempdir().unwrap();
        let (work_tree, checkout, multica) = checkout(root.path(), CONTRACT);
        fs::create_dir_all(work_tree.join("src/orders")).unwrap();
        fs::write(work_tree.join("src/orders/create.rs"), "fn create() {}").unwrap();
        other_issue(root.path(), Some("area:orders"));
        fs::write(root.path().join("refuse-post"), "").unwrap();

        let failed = publish(&checkout, &multica, &work(false), None, at(0)).unwrap();
        assert!(matches!(failed, Outcome::Published { .. }));
        assert_eq!(failed.failed_notices(), 1);
        assert_eq!(writes(root.path()), "set steprail.snapshot\n");
        let intent = published(root.path());
        assert_eq!(
            (
                intent.telling.get("issue-20").map(String::as_str),
                intent.told.len()
            ),
            (Some("APP-20"), 0)
        );

        fs::remove_file(root.path().join("refuse-post")).unwrap();
        let told = publish(&checkout, &multica, &work(false), None, at(1)).unwrap();
        assert!(
            said(&told).contains("\nTold APP-20 on its issue"),
            "{told:?}"
        );
        let recorded = published(root.path());
        assert!(recorded.telling.is_empty());
        assert_eq!(recorded.told["issue-20"].comment, "c-1");
        let calls = fs::read_to_string(root.path().join("calls")).unwrap();
        let first_write = calls
            .find("issue metadata set issue-9 --key steprail.snapshot")
            .unwrap();
        let first_post = calls.find("issue comment add issue-20 ").unwrap();
        assert!(first_write < first_post, "{calls}");
    }

    #[test]
    fn a_sub_issue_sharing_its_parent_s_scopes_is_not_told_of_them() {
        let root = tempfile::tempdir().unwrap();
        let (work_tree, checkout, multica) = checkout(root.path(), CONTRACT);
        fs::create_dir_all(work_tree.join("src/orders")).unwrap();
        fs::write(work_tree.join("src/orders/create.rs"), "fn create() {}").unwrap();
        other_issue_under(root.path(), Some("area:orders"), Some("issue-9"));

        let outcome = publish(&checkout, &multica, &work(false), None, at(0)).unwrap();
        assert!(!said(&outcome).contains("APP-20"), "{outcome:?}");
        assert!(published(root.path()).told.is_empty());
    }

    #[test]
    fn a_publish_tells_the_issues_sharing_its_scopes_and_clear_withdraws_what_it_told_first() {
        let root = tempfile::tempdir().unwrap();
        let (work_tree, checkout, multica) = checkout(root.path(), CONTRACT);
        fs::create_dir_all(work_tree.join("src/orders")).unwrap();
        fs::write(work_tree.join("src/orders/create.rs"), "fn create() {}").unwrap();
        let other = |scopes| other_issue(root.path(), scopes);
        let told = || published(root.path()).told;

        other(Some("area:orders"));
        let outcome = publish(&checkout, &multica, &work(false), None, at(0)).unwrap();
        assert!(
            said(&outcome)
                .contains("\nTold APP-20 on its issue of the scopes it shares with this one."),
            "{outcome:?}"
        );
        let report =
            serde_json::to_value(WorktreeOutcomes::one(work_tree.clone(), Ok(outcome)).report())
                .unwrap();
        assert_eq!(
            report["worktrees"][0]["notices"],
            serde_json::json!({
                "sharing": [{"issue": "APP-20", "scopes": [{"scope": "area:orders",
                    "here": "2026-12-04T10:00:00Z", "here_kind": "changed",
                    "there": "2026-12-04T09:00:00Z", "there_kind": "changed"}]}],
                "done": [{"issue": "APP-20", "act": "told"}],
                "failed": []
            })
        );
        let failed = WorktreeOutcomes::one(
            work_tree.clone(),
            Err(PublishError::TooLong(SignedDuration::from_hours(1))),
        );
        assert_eq!(
            serde_json::to_value(failed.report()).unwrap()["worktrees"][0],
            serde_json::json!({"root": work_tree.display().to_string(), "outcome": "failed",
                "error": "a snapshot valid for 1h would hold past the last time Steprail can write"})
        );
        assert!(
            fs::read_to_string(root.path().join("calls"))
                .unwrap()
                .contains("issue comment add issue-20 ")
        );
        assert_eq!(told()["issue-20"].comment, "c-1");
        let notice = fs::read_to_string(root.path().join("posted-1")).unwrap();
        fs::write(
            root.path().join("timeline-issue-20.json"),
            serde_json::json!([{"type": "comment", "id": "c-1", "actor_type": "member", "actor_id": "u1",
                "created_at": "2026-12-04T10:00:00Z", "updated_at": "2026-12-04T10:00:00Z",
                "content": notice, "revision": 1}])
            .to_string(),
        )
        .unwrap();
        assert!(matches!(
            publish(&checkout, &multica, &work(false), None, at(1)).unwrap(),
            Outcome::Unchanged { .. }
        ));

        other(None);
        assert!(matches!(
            publish(&checkout, &multica, &work(false), None, at(2)).unwrap(),
            Outcome::Published { .. }
        ));
        assert!(root.path().join("resolved-c-1").exists());
        assert!(told().is_empty(), "the snapshot kept a withdrawn notice");

        other(Some("area:orders"));
        publish(&checkout, &multica, &work(false), None, at(3)).unwrap();
        assert_eq!(told()["issue-20"].comment, "c-1");
        fs::remove_file(root.path().join("resolved-c-1")).unwrap();
        fs::write(root.path().join("refuse-resolve"), "").unwrap();
        assert!(matches!(
            publish(&checkout, &multica, &clearing(None), None, at(4)),
            Err(PublishError::Withdrawing { .. })
        ));
        assert_eq!(told()["issue-20"].comment, "c-1");

        fs::remove_file(root.path().join("refuse-resolve")).unwrap();
        assert!(matches!(
            publish(&checkout, &multica, &clearing(None), None, at(5)).unwrap(),
            Outcome::Cleared { .. }
        ));
        assert!(root.path().join("resolved-c-1").exists());
        assert!(!root.path().join("meta-steprail.snapshot").exists());
    }
}
