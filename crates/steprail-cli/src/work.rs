//! `steprail work`: the verbs a repository's tooling calls as the work on a branch starts, goes to
//! review, waits on other issues, is noted, lands or is dropped. Each finds the issue the branch
//! records, keeps it in the status the verb asks for by the rule the step tools keep
//! ([`issue_status::keep`]), and leaves at most one comment for the people following it, so a
//! repository that commits with its own tooling keeps its board without code of its own. A call
//! writes only what is not there yet: called again with the same values, it writes nothing.

use std::fmt::{self, Write as _};
use std::fs;
use std::io;
use std::path::PathBuf;

use jiff::Timestamp;
use steprail_contract::{LeftReason, WorkOutcome, WorkSkip, WorkedIssue};
use steprail_multica::{
    Issue, IssueId, IssueKey, IssueUpdate, Multica, MulticaError, Named, NewAssignee, NewIssue,
    OnMerge, Project, ProjectId, RunStart, StatusCatalog, StatusCategory, StatusKey, UserId,
};

use crate::base_branch::{self, BaseBranch, BaseBranchError, ProjectError};
use crate::git::{Git, GitError};
use crate::issue_branch::{self, BranchError, OnBranch};
use crate::issue_comment;
use crate::issue_status::{self, Keep, Left};
use crate::marker;
use crate::publish::{self, PublishError, Reads};
use crate::roadmap::{self, ItemError};
use crate::sha256;

/// The marker kind of the comments the verbs leave, by which reading new comments passes over them.
pub(crate) const KIND: &str = "work";

/// One call of a verb on the branch the checkout is on.
#[derive(Debug, Clone)]
pub(crate) struct Call {
    pub(crate) verb: Verb,
    /// The branch the checkout must be on for the call to write anything.
    pub(crate) expected_branch: Option<String>,
    /// One line for the people following the issue.
    pub(crate) message: Option<String>,
    /// The commit the work is at.
    pub(crate) commit: Option<String>,
}

/// What a call asks of the issue.
#[derive(Debug, Clone)]
pub(crate) enum Verb {
    /// The work is under way: `in_progress`.
    Start(Start),
    /// The work is handed over for review: `in_review`.
    Review {
        round: Option<u32>,
        pull_request: Option<String>,
    },
    /// The work waits on the issues `on`, or on what the message says: `blocked`.
    Wait { on: Vec<IssueKey> },
    /// Something to record that moves no status, such as a pause or a hand-over.
    Note,
    /// The work landed, by the pull request `pull_request` if one landed it: `done`, once its
    /// snapshot and scope notices are withdrawn.
    Land { pull_request: Option<String> },
    /// The work was dropped: `cancelled`, once its snapshot and scope notices are withdrawn.
    Drop,
}

/// How `start` chooses the issue when no unfinished issue records the branch.
#[derive(Debug, Clone, Default)]
pub(crate) struct Start {
    /// The issue to link, by key or id.
    pub(crate) issue: Option<String>,
    /// Move the named issue's record from the branch it records to this one.
    pub(crate) rebind: bool,
    /// The title of the issue to create, which an issue linked already is brought to.
    pub(crate) title: Option<String>,
    /// The description of the issue to create, which an issue linked already is brought to.
    pub(crate) description: Option<String>,
    /// The project the issue must be in, and a new one is created in.
    pub(crate) project: Option<String>,
    /// The member, by name or user id, a new issue or one with no assignee is assigned to. An
    /// assignee the issue has stays.
    pub(crate) assignee: Option<String>,
    /// The roadmap item the work goes under, by its key or one of its refs: the issue is a
    /// sub-issue of the item's issue, in its project.
    pub(crate) parent: Option<String>,
}

impl Verb {
    fn name(&self) -> &'static str {
        match self {
            Self::Start(_) => "start",
            Self::Review { .. } => "review",
            Self::Wait { .. } => "wait",
            Self::Note => "note",
            Self::Land { .. } => "land",
            Self::Drop => "drop",
        }
    }

    /// The status the verb keeps the issue in, or `None` for one that moves none.
    pub(crate) fn wanted(&self) -> Option<StatusKey> {
        match self {
            Self::Start(_) => Some(StatusKey::in_progress()),
            Self::Review { .. } => Some(StatusKey::in_review()),
            Self::Wait { .. } => Some(StatusKey::blocked()),
            Self::Note => None,
            Self::Land { .. } => Some(StatusKey::done()),
            Self::Drop => Some(StatusKey::cancelled()),
        }
    }
}

/// What a call did.
#[derive(Debug)]
pub(crate) enum Outcome {
    /// It wrote nothing.
    Skipped(Skip),
    /// It worked on an issue.
    Worked(Box<Worked>),
}

/// Why a call wrote nothing.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Skip {
    Busy,
    Detached,
    OtherBranch { expected: String, current: String },
    NoIssue { branch: String },
    SeveralFinished { branch: String, keys: Vec<IssueKey> },
}

/// The issue a call worked on, as it left it.
#[derive(Debug)]
pub(crate) struct Worked {
    pub(crate) key: IssueKey,
    pub(crate) project: Option<ProjectId>,
    pub(crate) status: StatusKey,
    pub(crate) change: Change,
    /// The branch record it moved, from and to.
    pub(crate) rebound: Option<(String, String)>,
    /// The member the call assigned the issue to, by name.
    pub(crate) assigned: Option<String>,
    /// The issue of the roadmap item the work goes under, which the call moved to `in_progress`.
    pub(crate) moved_item: Option<IssueKey>,
    /// The issue of the roadmap item the work went under, which the call closed in the status, as
    /// the roadmap no longer plans the item and the call ended the last of its sub-issues.
    pub(crate) closed_item: Option<(IssueKey, StatusKey)>,
    /// The idempotency key of the call's comment, which the issue holds, left by the call or by an
    /// earlier one with the same values, since Multica keeps one comment for one key; `None` when
    /// the call had nothing to say.
    pub(crate) comment: Option<String>,
}

/// What became of the issue's status.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// The issue was created in it.
    Created,
    Moved {
        from: StatusKey,
    },
    /// It was there already, or the verb moves none.
    Unchanged,
    /// It stays where it is, which the verb does not move it out of.
    Left {
        wanted: StatusKey,
        left: Left,
    },
}

/// Why a call could not do what it was asked.
#[derive(Debug, thiserror::Error)]
pub(crate) enum WorkError {
    #[error(transparent)]
    Git(#[from] GitError),
    #[error(transparent)]
    Multica(#[from] MulticaError),
    #[error(transparent)]
    Branch(#[from] BranchError),
    #[error(transparent)]
    BaseBranch(#[from] BaseBranchError),
    #[error(transparent)]
    Publish(#[from] PublishError),
    #[error(
        "no unfinished issue records the branch `{0}`: name one with --issue <key>, or create one with --title <title>"
    )]
    NothingToStart(String),
    #[error("the branch `{branch}` is recorded by {recorded}, not by the issue --issue names")]
    BranchRecordedByAnother { branch: String, recorded: IssueKey },
    #[error("{key} is in {}, not in the project --project names", in_project.as_ref().map_or("no project", AsRef::as_ref))]
    OtherProject {
        key: IssueKey,
        in_project: Option<ProjectId>,
    },
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error(transparent)]
    Item(#[from] ItemError),
    #[error("{key} is not a sub-issue of {item}, the issue of the roadmap item --parent names")]
    NotUnderItem { key: IssueKey, item: IssueKey },
    #[error(
        "an earlier `steprail work start` on `{branch}` created {key} and was stopped before recording the branch, and {cause}: call start with the --project and --parent that one was given to finish it, or cancel {key} and call start again to create another"
    )]
    NotAdoptable {
        branch: String,
        key: IssueKey,
        cause: Box<WorkError>,
    },
    #[error("cannot keep {}: {cause}", path.display())]
    Receipt { path: PathBuf, cause: io::Error },
    #[error(
        "Multica gave no issue titled \"{title}\": {cause}\nWhile an unfinished issue of the project has that title, such as one an earlier start created before it was stopped, Multica creates no other and names that one: link it with `steprail work start --issue <key>`, or give another --title"
    )]
    NotCreated {
        title: String,
        cause: Box<MulticaError>,
    },
    #[error(
        "cannot read the issue an earlier `steprail work start` on `{branch}` created: {cause}; if it is gone, remove {} and call start again",
        path.display()
    )]
    Adopting {
        branch: String,
        path: PathBuf,
        cause: Box<MulticaError>,
    },
    #[error(
        "{holder} recorded the branch `{branch}` as a start recorded it for {key}, which it created for the same work, and keeps it;{} Cancel {key} if it duplicates {holder}, and call start again to work on {holder}",
        left.told(key)
    )]
    DuplicateStays {
        key: IssueKey,
        holder: IssueKey,
        branch: String,
        left: Left,
    },
    #[error(
        "created {key} for `{branch}`, but it does not record the branch yet: {cause}; `steprail work start --issue {key}` on the branch records it"
    )]
    Unrecorded {
        key: IssueKey,
        branch: String,
        cause: Box<BranchError>,
    },
}

/// Does what `call` asks of the issue the checkout `git` is on the branch of, at `now`.
pub(crate) fn run(
    git: &Git,
    multica: &Multica,
    call: &Call,
    now: Timestamp,
) -> Result<Outcome, WorkError> {
    let Some(_held) = publish::hold(git)? else {
        return Ok(Outcome::Skipped(Skip::Busy));
    };
    let Some(branch) = git.current_branch()? else {
        return Ok(Outcome::Skipped(Skip::Detached));
    };
    if let Some(expected) = &call.expected_branch
        && *expected != branch
    {
        return Ok(Outcome::Skipped(Skip::OtherBranch {
            expected: expected.clone(),
            current: branch,
        }));
    }
    let mut reads = Reads::new(multica, git)?;
    let on_branch = reads.issue_on(&branch)?;
    let started = match &call.verb {
        Verb::Start(start) => {
            let recording = match on_branch {
                OnBranch::Unfinished(issue) => Some(issue),
                OnBranch::Finished(_) | OnBranch::SeveralFinished(_) | OnBranch::Nothing => None,
            };
            started(git, multica, &mut reads, start, &branch, recording, now)?
        }
        _ => match on_branch {
            OnBranch::Unfinished(issue) | OnBranch::Finished(issue) => Started::recording(issue),
            OnBranch::SeveralFinished(issues) => {
                return Ok(Outcome::Skipped(Skip::SeveralFinished {
                    branch,
                    keys: issues.into_iter().map(|issue| issue.key).collect(),
                }));
            }
            OnBranch::Nothing => return Ok(Outcome::Skipped(Skip::NoIssue { branch })),
        },
    };
    brought(multica, &mut reads, call, started, &branch, None, now)
        .map(|worked| Outcome::Worked(Box::new(worked)))
}

/// Brings `issue`, which records `branch`, to what `call` asks at `now`, as the verb on a checkout of
/// the branch would, without one. `said_before` is the key of the comment the issue was last brought
/// with, if the caller kept it: while nothing moves, the same comment is not asked for again.
pub(crate) fn on_issue(
    multica: &Multica,
    reads: &mut Reads<'_>,
    call: &Call,
    issue: Issue,
    branch: &str,
    said_before: Option<&str>,
    now: Timestamp,
) -> Result<Worked, WorkError> {
    brought(
        multica,
        reads,
        call,
        Started::recording(issue),
        branch,
        said_before,
        now,
    )
}

/// What the status of `issue` would become, were `verb` asked of it.
pub(crate) fn planned_change(
    multica: &Multica,
    catalog: &StatusCatalog,
    issue: &Issue,
    verb: &Verb,
) -> Result<Change, WorkError> {
    match verb.wanted() {
        Some(wanted) => status_change(multica, catalog, issue, wanted),
        None => Ok(Change::Unchanged),
    }
}

/// Brings the issue `start` came to on `branch` to what `call` asks, at `now`, leaving the call's
/// comment unless it is `said_before` and nothing moves.
fn brought(
    multica: &Multica,
    reads: &mut Reads<'_>,
    call: &Call,
    started: Started,
    branch: &str,
    said_before: Option<&str>,
    now: Timestamp,
) -> Result<Worked, WorkError> {
    let Started {
        issue,
        linked,
        assigned,
        moved_item,
    } = started;
    if matches!(call.verb, Verb::Land { .. } | Verb::Drop) {
        publish::clear(reads, &issue, now)?;
    }
    if let Verb::Wait { on } = &call.verb {
        for blocker in on {
            if !issue.blockers.iter().any(|known| known.key == *blocker) {
                multica.add_blocker(&issue.id, blocker)?;
            }
        }
    }
    let (change, status) = match (&linked, call.verb.wanted()) {
        (Linked::Created | Linked::Adopted, _) => (Change::Created, issue.status.clone()),
        (_, None) => (Change::Unchanged, issue.status.clone()),
        (_, Some(wanted)) => {
            let change = status_change(multica, reads.catalog(), &issue, wanted.clone())?;
            let status = match change {
                Change::Moved { .. } => wanted,
                Change::Created | Change::Unchanged | Change::Left { .. } => issue.status.clone(),
            };
            (change, status)
        }
    };
    let rebound = match linked {
        Linked::Rebound { from } => Some((from, branch.to_owned())),
        Linked::Created | Linked::Adopted | Linked::Already | Linked::Bound => None,
    };
    let said = Said {
        call,
        rebound: rebound.as_ref(),
    };
    // The comment goes before the move, so a call retried after either failed finds the status
    // where it was and leaves the comment once, under the same key.
    let comment = if matches!(change, Change::Created | Change::Moved { .. }) || said.has_values() {
        let key = said.key(&issue, &status);
        if change != Change::Unchanged || said_before != Some(key.as_str()) {
            multica.comment_once(&issue.id, None, &said.to_string(), &key)?;
        }
        Some(key)
    } else {
        None
    };
    if matches!(change, Change::Moved { .. }) {
        multica.set_status(&issue.id, &status, RunStart::Suppressed)?;
    }
    let closed_item = match (&call.verb, &issue.parent) {
        (Verb::Land { .. } | Verb::Drop, Some(item)) => {
            close_left_item(multica, reads.catalog(), item)?
        }
        _ => None,
    };
    Ok(Worked {
        key: issue.key,
        project: issue.project,
        status,
        change,
        rebound,
        assigned,
        moved_item,
        closed_item,
        comment,
    })
}

/// Closes `item`, the issue a landed or dropped issue goes under, when it keeps a roadmap item the
/// roadmap no longer plans and every sub-issue of it is finished now, in the status and as far as
/// its status lets it, as `steprail roadmap` would: whichever of the two comes later closes it.
fn close_left_item(
    multica: &Multica,
    catalog: &StatusCatalog,
    item: &IssueId,
) -> Result<Option<(IssueKey, StatusKey)>, WorkError> {
    let item = multica.issue(item.as_ref())?;
    let Some(to) = roadmap::closing_left_item(multica, catalog, &item)? else {
        return Ok(None);
    };
    Ok(match status_change(multica, catalog, &item, to.clone())? {
        Change::Moved { .. } => {
            multica.set_status(&item.id, &to, RunStart::Suppressed)?;
            Some((item.key, to))
        }
        Change::Created | Change::Unchanged | Change::Left { .. } => None,
    })
}

/// The issue a call works on, as `start` came to it.
struct Started {
    issue: Issue,
    linked: Linked,
    /// The member `start` assigned it to, by name.
    assigned: Option<String>,
    /// The issue of the roadmap item the work goes under, which `start` moved to `in_progress`.
    moved_item: Option<IssueKey>,
}

impl Started {
    /// `issue`, which records the branch already.
    fn recording(issue: Issue) -> Self {
        Self {
            issue,
            linked: Linked::Already,
            assigned: None,
            moved_item: None,
        }
    }
}

/// How `start` came to the issue.
enum Linked {
    /// An issue recorded the branch already.
    Already,
    /// It created the issue, recording the branch.
    Created,
    /// An earlier `start` created the issue and stopped before recording the branch, which this
    /// one recorded.
    Adopted,
    /// The issue it named recorded no branch and records this one now.
    Bound,
    /// The issue it named recorded the branch `from` and records this one now.
    Rebound { from: String },
}

/// The issue `start` works on, on `branch`: the unfinished one recording the branch, else the one
/// it names, else one an earlier `start` created and was stopped before linking, else one it
/// creates, under the issue of the roadmap item it names if it names one; brought to the title and
/// description it gives, assigned to the member it names when it has no assignee, and refused when
/// not in the project it names or not under that item's issue. The project, the member and the
/// item are found, and an issue it did not create is checked against them, before the branch is
/// recorded; the item's issue is moved to `in_progress` once the work under it starts.
fn started(
    git: &Git,
    multica: &Multica,
    reads: &mut Reads<'_>,
    start: &Start,
    branch: &str,
    recording: Option<Issue>,
    now: Timestamp,
) -> Result<Started, WorkError> {
    let project = start
        .project
        .as_deref()
        .map(|name| multica.project(name))
        .transpose()?;
    let member = start
        .assignee
        .as_deref()
        .map(|name| multica.member(name))
        .transpose()?;
    let item = named_item(reads, start, project.as_ref())?;
    let receipt = Receipt::of(git, branch)?;
    let (issue, linked) = match (recording, &start.issue) {
        (Some(recording), Some(named)) => {
            let named = multica.issue(named)?;
            if named.id != recording.id {
                return Err(WorkError::BranchRecordedByAnother {
                    branch: branch.to_owned(),
                    recorded: recording.key,
                });
            }
            (recording, Linked::Already)
        }
        (Some(recording), None) => (recording, Linked::Already),
        (None, Some(named)) => {
            let named = multica.issue(named)?;
            in_project(&named, project.as_ref())?;
            linked(git, multica, reads, start, branch, named, now)?
        }
        (None, None) => {
            let earlier = match receipt.read()? {
                Some(id) => adopted(
                    multica,
                    reads,
                    &receipt,
                    branch,
                    &id,
                    project.as_ref(),
                    item.as_ref(),
                )?,
                None => None,
            };
            match (earlier, &start.title) {
                (Some(earlier), _) => earlier,
                (None, Some(title)) => created(
                    git,
                    multica,
                    reads,
                    &receipt,
                    &NewWork {
                        title,
                        description: start.description.as_deref().unwrap_or_default(),
                        project: project.as_ref(),
                        parent: item.as_ref(),
                        assignee: member.as_ref(),
                    },
                    branch,
                )?,
                (None, None) => return Err(WorkError::NothingToStart(branch.to_owned())),
            }
        }
    };
    receipt.remove()?;
    in_project(&issue, project.as_ref())?;
    under(&issue, item.as_ref())?;
    let assigning = member.as_ref().filter(|_| issue.assignee.is_none());
    let update = IssueUpdate {
        title: start.title.as_deref().filter(|title| *title != issue.title),
        description: start
            .description
            .as_deref()
            .filter(|description| *description != issue.description),
        on_pull_request_merge: matches!(linked, Linked::Bound | Linked::Rebound { .. })
            .then_some(OnMerge::LeaveStatus),
        assignee: assigning.map(|member| NewAssignee::Member(&member.id)),
    };
    multica.update_issue(&issue.id, &update)?;
    let assigned = match linked {
        Linked::Created => member.as_ref(),
        Linked::Adopted | Linked::Already | Linked::Bound | Linked::Rebound { .. } => assigning,
    }
    .map(|member| member.name.clone());
    let moved_item = match item {
        Some(item) => start_item(multica, reads.catalog(), &item)?.then_some(item.key),
        None => None,
    };
    Ok(Started {
        issue,
        linked,
        assigned,
        moved_item,
    })
}

/// The issue of the roadmap item `start` names the work goes under, refused when not in `project`.
fn named_item(
    reads: &Reads<'_>,
    start: &Start,
    project: Option<&Project>,
) -> Result<Option<Issue>, WorkError> {
    let Some(name) = &start.parent else {
        return Ok(None);
    };
    let item = roadmap::item_named(reads.recording(), name)?;
    in_project(&item, project)?;
    Ok(Some(item))
}

/// Refuses `issue` when it is not a sub-issue of `item`, the issue of the roadmap item named.
fn under(issue: &Issue, item: Option<&Issue>) -> Result<(), WorkError> {
    match item {
        Some(item) if issue.parent.as_ref() != Some(&item.id) => Err(WorkError::NotUnderItem {
            key: issue.key.clone(),
            item: item.key.clone(),
        }),
        _ => Ok(()),
    }
}

/// Moves `item`, the issue of the roadmap item the work goes under, to `in_progress` while its work
/// has not started, as [`issue_status::keep`] lets it, and says whether it did.
fn start_item(multica: &Multica, catalog: &StatusCatalog, item: &Issue) -> Result<bool, WorkError> {
    if catalog.category(&item.status) != Some(&StatusCategory::Unstarted) {
        return Ok(false);
    }
    let started = StatusKey::in_progress();
    Ok(
        match status_change(multica, catalog, item, started.clone())? {
            Change::Moved { .. } => {
                multica.set_status(&item.id, &started, RunStart::Suppressed)?;
                true
            }
            Change::Created | Change::Unchanged | Change::Left { .. } => false,
        },
    )
}

/// Refuses `issue` when `project` names a project it is not in.
fn in_project(issue: &Issue, project: Option<&Project>) -> Result<(), WorkError> {
    match project {
        Some(project) if issue.project.as_ref() != Some(&project.id) => {
            Err(WorkError::OtherProject {
                key: issue.key.clone(),
                in_project: issue.project.clone(),
            })
        }
        _ => Ok(()),
    }
}

/// Links `issue` to `branch`: recording it when the issue records no branch, or moving the record
/// to it when `start.rebind` asks and the issue records another, after withdrawing the snapshot and
/// scope notices published from that branch.
fn linked(
    git: &Git,
    multica: &Multica,
    reads: &mut Reads<'_>,
    start: &Start,
    branch: &str,
    issue: Issue,
    now: Timestamp,
) -> Result<(Issue, Linked), WorkError> {
    issue_branch::in_repository(&issue, reads.repository())?;
    let recorded = issue_branch::recorded(&issue)?.map(str::to_owned);
    if recorded.as_deref() == Some(branch) {
        return Ok((issue, Linked::Already));
    }
    if let Some(recorded) = &recorded
        && !start.rebind
    {
        return Err(BranchError::Differs {
            key: issue.key.clone(),
            recorded: recorded.clone(),
        }
        .into());
    }
    let base_branch = BaseBranch::of_issue(multica, git, &issue)?;
    issue_branch::claim(
        multica,
        reads.catalog(),
        Some(&issue.id),
        branch,
        base_branch.name(),
        reads.repository(),
    )?;
    Ok(if let Some(from) = recorded {
        publish::clear(reads, &issue, now)?;
        issue_branch::rebind(multica, &issue, branch, reads.repository())?;
        (issue, Linked::Rebound { from })
    } else {
        issue_branch::record(multica, &issue, branch, reads.repository())?;
        (issue, Linked::Bound)
    })
}

/// The issue `start` creates when nothing it can link is there.
struct NewWork<'a> {
    title: &'a str,
    description: &'a str,
    /// The project it must be in.
    project: Option<&'a Project>,
    /// The issue of the roadmap item it goes under, whose project it is created in.
    parent: Option<&'a Issue>,
    assignee: Option<&'a Named<UserId>>,
}

/// Creates `new` in `in_progress` and records `branch` for it. Multica creates no issue while an
/// unfinished one of the same project and parent has the same title, so a `start` stopped before
/// Multica answered is followed by no second issue: the next one is refused and Multica names the
/// first. Once Multica answers, `receipt` keeps the issue until the caller removes it, so that a
/// `start` stopped before the branch is recorded is finished by the next one.
fn created(
    git: &Git,
    multica: &Multica,
    reads: &Reads<'_>,
    receipt: &Receipt,
    new: &NewWork<'_>,
    branch: &str,
) -> Result<(Issue, Linked), WorkError> {
    let project = match (
        new.parent.and_then(|item| item.project.clone()),
        new.project,
    ) {
        (Some(project), _) => project,
        (None, Some(project)) => project.id.clone(),
        (None, None) => base_branch::sole_project(multica, reads.repository())?.id,
    };
    let base_branch = BaseBranch::of_project(multica, git, Some(&project))?;
    issue_branch::claim(
        multica,
        reads.catalog(),
        None,
        branch,
        base_branch.name(),
        reads.repository(),
    )?;
    let issue = multica
        .create_issue(&NewIssue {
            title: new.title,
            description: new.description,
            project: project.as_ref(),
            parent: new.parent.map(|item| &item.id),
            assignee: new.assignee.map(|member| NewAssignee::Member(&member.id)),
            status: Some(&StatusKey::in_progress()),
            on_pull_request_merge: Some(OnMerge::LeaveStatus),
        })
        .map_err(|cause| WorkError::NotCreated {
            title: new.title.to_owned(),
            cause: Box::new(cause),
        })?;
    // A checkout that cannot keep the receipt, such as one whose git directory a sandbox holds
    // read-only, still records the branch: should that fail, the error names the issue to link.
    receipt.keep(&issue.id).ok();
    record_created(multica, reads, issue, branch, Linked::Created)
}

/// The issue an earlier `start` on `branch` created, `id`, with the branch recorded for it now; or
/// `None` once that issue ended, as when a person cancelled it, so that `start` creates another.
/// Refused, with nothing written, when the issue is not in `project` or not under `item`, since
/// that start was asked for other work.
fn adopted(
    multica: &Multica,
    reads: &Reads<'_>,
    receipt: &Receipt,
    branch: &str,
    id: &str,
    project: Option<&Project>,
    item: Option<&Issue>,
) -> Result<Option<(Issue, Linked)>, WorkError> {
    let issue = multica.issue(id).map_err(|cause| WorkError::Adopting {
        branch: branch.to_owned(),
        path: receipt.path.clone(),
        cause: Box::new(cause),
    })?;
    if !reads.catalog().unfinished().contains(&issue.status) {
        return Ok(None);
    }
    in_project(&issue, project)
        .and_then(|()| under(&issue, item))
        .map_err(|cause| WorkError::NotAdoptable {
            branch: branch.to_owned(),
            key: issue.key.clone(),
            cause: Box::new(cause),
        })?;
    record_created(multica, reads, issue, branch, Linked::Adopted).map(Some)
}

/// Records `branch` for `issue`, which `start` created. When another issue recorded the branch at
/// the same moment with a lower number, that one keeps it: `issue` is cancelled, as far as its
/// status lets it, and the other is worked on, as one that recorded the branch already.
fn record_created(
    multica: &Multica,
    reads: &Reads<'_>,
    issue: Issue,
    branch: &str,
    linked: Linked,
) -> Result<(Issue, Linked), WorkError> {
    match issue_branch::record(multica, &issue, branch, reads.repository()) {
        Ok(()) => Ok((issue, linked)),
        Err(BranchError::Taken { holder, .. }) => {
            match status_change(multica, reads.catalog(), &issue, StatusKey::cancelled())? {
                Change::Moved { .. } => {
                    multica.set_status(&issue.id, &StatusKey::cancelled(), RunStart::Suppressed)?;
                }
                Change::Left { left, .. } => {
                    return Err(WorkError::DuplicateStays {
                        key: issue.key,
                        holder,
                        branch: branch.to_owned(),
                        left,
                    });
                }
                Change::Created | Change::Unchanged => {}
            }
            Ok((multica.issue(holder.as_ref())?, Linked::Already))
        }
        Err(cause) => Err(WorkError::Unrecorded {
            key: issue.key,
            branch: branch.to_owned(),
            cause: Box::new(cause),
        }),
    }
}

/// Where a checkout keeps the issue `start` created on a branch until the issue records the branch,
/// so that a `start` stopped in between is finished by the next one on the branch. It is in the git
/// common directory, named for the branch, since git checks a branch out in one worktree at a time,
/// and holds the issue's id.
struct Receipt {
    path: PathBuf,
}

impl Receipt {
    fn of(git: &Git, branch: &str) -> Result<Self, WorkError> {
        Ok(Self {
            path: git
                .common_dir()?
                .join("steprail")
                .join("work-start")
                .join(sha256::hex(branch.as_bytes())),
        })
    }

    fn kept(&self, cause: io::Error) -> WorkError {
        WorkError::Receipt {
            path: self.path.clone(),
            cause,
        }
    }

    /// The id of the issue it keeps.
    fn read(&self) -> Result<Option<String>, WorkError> {
        match fs::read_to_string(&self.path) {
            Ok(id) => Ok(Some(id)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(self.kept(error)),
        }
    }

    /// Keeps `issue`, replacing the file whole so a reader never sees half of one.
    fn keep(&self, issue: &IssueId) -> io::Result<()> {
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        let written = self.path.with_extension("new");
        fs::write(&written, issue.as_ref())?;
        fs::rename(&written, &self.path)
    }

    fn remove(&self) -> Result<(), WorkError> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(self.kept(error)),
        }
    }
}

/// What keeping `issue` in `wanted` asks for, as [`issue_status::keep`] says; a move is the
/// caller's to make.
fn status_change(
    multica: &Multica,
    catalog: &StatusCatalog,
    issue: &Issue,
    wanted: StatusKey,
) -> Result<Change, WorkError> {
    // A status that is the one wanted already, or backlog, is kept whatever the project follows, so
    // the projects are read only for an issue that may move.
    let follows_workflow = match &issue.project {
        Some(project) if issue.status != wanted && !issue.status.is_backlog() => multica
            .projects()?
            .iter()
            .any(|listed| listed.id == *project && listed.workflow.is_some()),
        _ => false,
    };
    Ok(
        match issue_status::keep(&issue.status, &wanted, catalog, follows_workflow) {
            Keep::Already => Change::Unchanged,
            Keep::Left(left) => Change::Left { wanted, left },
            Keep::Move => Change::Moved {
                from: issue.status.clone(),
            },
        },
    )
}

/// The comment a call leaves: what the verb says of the work, then the values it was given.
struct Said<'a> {
    call: &'a Call,
    rebound: Option<&'a (String, String)>,
}

impl Said<'_> {
    /// Whether the call was given anything to record beyond its verb.
    fn has_values(&self) -> bool {
        let call = self.call;
        call.message.is_some()
            || call.commit.is_some()
            || self.rebound.is_some()
            || match &call.verb {
                Verb::Review {
                    round,
                    pull_request,
                } => round.is_some() || pull_request.is_some(),
                Verb::Wait { on } => !on.is_empty(),
                Verb::Land { pull_request } => pull_request.is_some(),
                Verb::Start(_) | Verb::Note | Verb::Drop => false,
            }
    }

    /// The idempotency key of the comment on `issue`, left in `status`: the same call with the
    /// same values leaves it once.
    fn key(&self, issue: &Issue, status: &StatusKey) -> String {
        let call = self.call;
        let mut material = format!(
            "{}\n{}\n{status}\n{}\n{}\n",
            issue.id.as_ref(),
            call.verb.name(),
            call.message.as_deref().unwrap_or_default(),
            call.commit.as_deref().unwrap_or_default(),
        );
        match &call.verb {
            Verb::Review {
                round,
                pull_request,
            } => {
                let _ = write!(
                    material,
                    "{}\n{}",
                    round.map_or_default(|round| round.to_string()),
                    pull_request.as_deref().unwrap_or_default()
                );
            }
            Verb::Wait { on } => {
                for blocker in on {
                    let _ = writeln!(material, "{blocker}");
                }
            }
            Verb::Land { pull_request } => {
                let _ = write!(material, "{}", pull_request.as_deref().unwrap_or_default());
            }
            Verb::Start(_) | Verb::Note | Verb::Drop => {}
        }
        if let Some((from, to)) = self.rebound {
            let _ = write!(material, "\n{from}\n{to}");
        }
        format!("steprail-work-{}", sha256::hex(material.as_bytes()))
    }

    fn headline(&self) -> String {
        let message = self.call.message.as_deref();
        match &self.call.verb {
            Verb::Start(_) => "작업을 진행합니다.".to_owned(),
            Verb::Review {
                round: Some(round), ..
            } => format!("{round}차 리뷰를 기다립니다."),
            Verb::Review { round: None, .. } => "리뷰를 기다립니다.".to_owned(),
            Verb::Wait { .. } => {
                format!("기다립니다: {}", message.unwrap_or("다른 이슈"))
            }
            Verb::Note => message.unwrap_or("작업을 기록합니다.").to_owned(),
            Verb::Land { .. } => "착지했습니다.".to_owned(),
            Verb::Drop => "철회했습니다.".to_owned(),
        }
    }
}

/// As Multica shows it to the people following the issue.
impl fmt::Display for Said<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let call = self.call;
        f.write_str(&issue_comment::opening(&self.headline(), &[]))?;
        if let Some(message) = &call.message
            && !matches!(call.verb, Verb::Wait { .. } | Verb::Note)
        {
            writeln!(f, "{message}\n")?;
        }
        let mut facts = Vec::new();
        if let Some((from, to)) = self.rebound {
            facts.push(format!("브랜치: `{from}`에서 `{to}`로 옮겼습니다."));
        }
        if let Some(commit) = &call.commit {
            facts.push(format!("커밋: `{commit}`"));
        }
        match &call.verb {
            Verb::Review {
                pull_request: Some(url),
                ..
            }
            | Verb::Land {
                pull_request: Some(url),
            } => facts.push(format!("풀 리퀘스트: {url}")),
            Verb::Wait { on } if !on.is_empty() => {
                let keys: Vec<String> = on.iter().map(ToString::to_string).collect();
                facts.push(format!("기다리는 이슈: {}", keys.join(", ")));
            }
            _ => {}
        }
        for fact in &facts {
            writeln!(f, "- {fact}")?;
        }
        if !facts.is_empty() {
            writeln!(f)?;
        }
        f.write_str(&marker::block(KIND, "version=0"))
    }
}

impl Outcome {
    /// As `steprail work --format json` reports it.
    pub(crate) fn reported(&self) -> WorkOutcome {
        match self {
            Self::Skipped(skip) => WorkOutcome::Skipped(match skip {
                Skip::Busy => WorkSkip::Busy,
                Skip::Detached => WorkSkip::Detached,
                Skip::OtherBranch { expected, current } => WorkSkip::OtherBranch {
                    expected: expected.clone(),
                    current: current.clone(),
                },
                Skip::NoIssue { branch } => WorkSkip::NoIssue {
                    branch: branch.clone(),
                },
                Skip::SeveralFinished { branch, keys } => WorkSkip::SeveralFinished {
                    branch: branch.clone(),
                    issues: keys.iter().map(ToString::to_string).collect(),
                },
            }),
            Self::Worked(worked) => {
                let issue = WorkedIssue {
                    issue: worked.key.to_string(),
                    project: worked.project.as_ref().map(ToString::to_string),
                    status: worked.status.to_string(),
                    commented: worked.comment.is_some(),
                };
                match &worked.change {
                    Change::Created => WorkOutcome::Created { issue },
                    Change::Moved { from } => WorkOutcome::Moved {
                        issue,
                        from: from.to_string(),
                    },
                    Change::Unchanged => WorkOutcome::Unchanged { issue },
                    Change::Left { wanted, left } => WorkOutcome::Left {
                        issue,
                        wanted: wanted.to_string(),
                        reason: match left {
                            Left::Backlog => LeftReason::Backlog,
                            Left::Workflow(_) => LeftReason::Workflow,
                            Left::Ended(_) => LeftReason::Ended,
                            Left::Unknown(_) => LeftReason::Unknown,
                        },
                    },
                }
            }
        }
    }
}

/// As the person or the tool that called the verb reads it.
impl fmt::Display for Outcome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let worked = match self {
            Self::Skipped(Skip::Busy) => {
                return f.write_str(
                    "Nothing written: another publish or work call holds this worktree.",
                );
            }
            Self::Skipped(Skip::Detached) => {
                return f.write_str("Nothing written: HEAD is on no branch.");
            }
            Self::Skipped(Skip::OtherBranch { expected, current }) => {
                return write!(
                    f,
                    "Nothing written: HEAD is on `{current}`, not on `{expected}`."
                );
            }
            Self::Skipped(Skip::NoIssue { branch }) => {
                return write!(
                    f,
                    "Nothing written: no issue records the branch `{branch}` in this repository; `steprail work start` links one."
                );
            }
            Self::Skipped(Skip::SeveralFinished { branch, keys }) => {
                return write!(
                    f,
                    "Nothing written: {} all record the branch `{branch}` and all are finished, so none of them is its issue; `steprail work start` links the work on it now.",
                    keys.iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            Self::Worked(worked) => worked,
        };
        write!(f, "{worked}")
    }
}

/// What a call did to its issue, as a sentence or two.
impl fmt::Display for Worked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let worked = self;
        let key = &worked.key;
        if let Some((from, to)) = &worked.rebound {
            write!(
                f,
                "{key} records the branch `{to}` now, in place of `{from}`. "
            )?;
        }
        match &worked.change {
            Change::Created => write!(f, "Created {key} in `{}`.", worked.status)?,
            Change::Moved { from } => {
                write!(f, "Moved {key} from `{from}` to `{}`.", worked.status)?;
            }
            Change::Unchanged => write!(f, "{key} stays in `{}`.", worked.status)?,
            Change::Left { left, .. } => f.write_str(left.told(key).trim_start())?,
        }
        if let Some(member) = &worked.assigned {
            write!(f, " Assigned it to {member}.")?;
        }
        if let Some(item) = &worked.moved_item {
            write!(
                f,
                " Moved its roadmap item's issue {item} to `in_progress`."
            )?;
        }
        if let Some((item, to)) = &worked.closed_item {
            write!(
                f,
                " Moved its roadmap item's issue {item} to `{to}`: the roadmap no longer plans the item and every sub-issue of it is finished."
            )?;
        }
        if worked.comment.is_some() {
            f.write_str(" Its comment is on the issue.")?;
        }
        Ok(())
    }
}

/// The checkout and the fake `multica` the tests of the commands that keep issues share.
#[cfg(test)]
pub(crate) mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use jiff::SignedDuration;
    use steprail_contract::{WorkOutcome, WorkedIssue};

    use super::*;
    use crate::publish::Publishing;

    /// A `multica` whose issues are the folders `issues/<id>`, each holding its `key`, `number`,
    /// `title`, `status` and, when it has them, `description`, `project`, `blocked-by` (a key to a
    /// line), `pr-auto-complete`, `assignee` (a member's user id) and its metadata as `meta-<key>`. A listing filters them by the
    /// statuses, project and metadata it names, and `issue children` lists those whose `parent` is the
    /// issue. A comment is saved as the issue's `comment-<n>`
    /// unless its idempotency key was given before, and refused once while `refuse-comment` is there. Each call is appended to `calls`; each metadata
    /// write and status move to `writes`, and a status move that would start a run is refused. While
    /// `refuse-metadata` is there, the next metadata write is refused; while `drop-create-answer` is,
    /// the next issue is created but its answer lost. As Multica does, it creates no issue while an
    /// unfinished one of the same project and parent has the same title, nor one from an empty
    /// description.
    /// When `race` names an issue, the first branch recorded is recorded for that issue at the same
    /// moment, as another checkout claiming it would.
    const FAKE_MULTICA: &str = r#"#!/bin/sh
dir="$(dirname "$0")"
echo "$*" >> "$dir/calls"
esc() { sed 's/\\/\\\\/g; s/"/\\"/g' "$1" | awk 'NR > 1 { printf "\\n" } { printf "%s", $0 }'; }
meta() {
  sep=''
  printf '{'
  for file in "$1"/meta-*; do
    [ -f "$file" ] || continue
    printf '%s"%s": "%s"' "$sep" "${file##*/meta-}" "$(esc "$file")"
    sep=', '
  done
  printf '}'
}
blockers() {
  sep=''
  printf '['
  [ -f "$1/blocked-by" ] && while read -r key; do
    printf '%s{"id": "id-%s", "identifier": "%s", "closed": false}' "$sep" "$key" "$key"
    sep=', '
  done < "$1/blocked-by"
  printf ']'
}
json() {
  description=null; [ -f "$1/description" ] && description="\"$(esc "$1/description")\""
  project=null; [ -f "$1/project" ] && project="\"$(cat "$1/project")\""
  assignee='"assignee_type": null, "assignee_id": null'
  [ -f "$1/assignee" ] && assignee="\"assignee_type\": \"member\", \"assignee_id\": \"$(cat "$1/assignee")\""
  parent=null; [ -f "$1/parent" ] && parent="\"$(cat "$1/parent")\""
  printf '{"id": "%s", "identifier": "%s", "number": %s, "title": "%s", "description": %s, "status": "%s", "project_id": %s, "parent_issue_id": %s, %s, "metadata": %s, "blocked_by": %s}' \
    "${1##*/}" "$(cat "$1/key")" "$(cat "$1/number")" "$(esc "$1/title")" "$description" "$(cat "$1/status")" "$project" "$parent" "$assignee" "$(meta "$1")" "$(blockers "$1")"
}
find_issue() {
  for i in "$dir"/issues/*; do
    if [ "${i##*/}" = "$1" ] || [ "$(cat "$i/key")" = "$1" ]; then echo "$i"; return 0; fi
  done
  echo "no issue $1" >&2
  return 1
}
case "$1 $2" in
  "issue list")
    shift 2
    statuses='' project='' key='' value=''
    while [ $# -gt 0 ]; do
      case "$1" in
        --status) statuses=",$2,"; shift 2 ;;
        --project) project="$2"; shift 2 ;;
        --metadata)
          pair="$(printf '%s' "$2" | sed 's/^"//; s/"$//; s/""/"/g')"
          key="${pair%%=*}"; value="${pair#*=}"; value="${value#\"}"; value="${value%\"}"
          shift 2 ;;
        *) shift ;;
      esac
    done
    sep=''
    printf '{"issues": ['
    for i in "$dir"/issues/*; do
      [ -d "$i" ] || continue
      case "$statuses" in *",$(cat "$i/status"),"*) ;; *) continue ;; esac
      [ -z "$project" ] || [ "$(cat "$i/project" 2>/dev/null)" = "$project" ] || continue
      [ -z "$key" ] || [ "$(cat "$i/meta-$key" 2>/dev/null)" = "$value" ] || continue
      printf '%s%s' "$sep" "$(json "$i")"
      sep=', '
    done
    printf '], "has_more": false}' ;;
  "issue get") i="$(find_issue "$3")" || exit 1; json "$i" ;;
  "issue children")
    sep=''
    printf '{"stages": [], "unstaged": ['
    for i in "$dir"/issues/*; do
      [ -d "$i" ] && [ "$(cat "$i/parent" 2>/dev/null)" = "$3" ] || continue
      printf '%s%s' "$sep" "$(json "$i")"
      sep=', '
    done
    printf ']}' ;;
  "issue create")
    title='' project='' parent=''
    previous=''
    for arg in "$@"; do
      case "$previous" in
        --title) title="$arg" ;;
        --project) project="$arg" ;;
        --parent) parent="$arg" ;;
      esac
      case "$arg" in
        --description-stdin)
          description="$(cat)"
          [ -n "$description" ] || { echo "stdin content for --description-stdin is empty" >&2; exit 1; } ;;
      esac
      previous="$arg"
    done
    for i in "$dir"/issues/*; do
      [ -d "$i" ] || continue
      case "$(cat "$i/status")" in done|cancelled) continue ;; esac
      [ "$(cat "$i/title")" = "$title" ] && [ "$(cat "$i/project" 2>/dev/null)" = "$project" ] \
        && [ "$(cat "$i/parent" 2>/dev/null)" = "$parent" ] || continue
      echo "Active duplicate issue exists: $(cat "$i/key") $title (status: $(cat "$i/status")). Set allow_duplicate=true or use --allow-duplicate to create another." >&2
      exit 1
    done
    n="$(cat "$dir/next" 2>/dev/null || echo 20)"
    echo $((n + 1)) > "$dir/next"
    i="$dir/issues/issue-$n"
    mkdir -p "$i"
    printf 'APP-%s' "$n" > "$i/key"
    printf '%s' "$n" > "$i/number"
    printf 'todo' > "$i/status"
    shift 2
    while [ $# -gt 0 ]; do
      case "$1" in
        --title) printf '%s' "$2" > "$i/title"; shift 2 ;;
        --description-stdin) printf '%s' "$description" > "$i/description"; shift ;;
        --project) printf '%s' "$2" > "$i/project"; shift 2 ;;
        --status) printf '%s' "$2" > "$i/status"; shift 2 ;;
        --pr-auto-complete) printf '%s' "$2" > "$i/pr-auto-complete"; shift 2 ;;
        --assignee-id) printf '%s' "$2" > "$i/assignee"; shift 2 ;;
        --parent) printf '%s' "$2" > "$i/parent"; shift 2 ;;
        *) shift ;;
      esac
    done
    if [ -f "$dir/drop-create-answer" ]; then
      rm "$dir/drop-create-answer"; echo "connection reset" >&2; exit 1
    fi
    json "$i" ;;
  "issue update")
    i="$(find_issue "$3")" || exit 1
    shift 3
    while [ $# -gt 0 ]; do
      case "$1" in
        --title) printf '%s' "$2" > "$i/title"; shift 2 ;;
        --description-stdin) cat > "$i/description"; shift ;;
        --pr-auto-complete) printf '%s' "$2" > "$i/pr-auto-complete"; shift 2 ;;
        --blocked-by) echo "$2" >> "$i/blocked-by"; shift 2 ;;
        --assignee-id) printf '%s' "$2" > "$i/assignee"; shift 2 ;;
        *) echo "unexpected: $1" >&2; exit 1 ;;
      esac
    done ;;
  "issue status")
    [ "$5" = --no-start ] || { echo "a run would start" >&2; exit 1; }
    i="$(find_issue "$3")" || exit 1
    echo "status ${i##*/} $4" >> "$dir/writes"
    printf '%s' "$4" > "$i/status" ;;
  "issue metadata")
    if [ -f "$dir/refuse-metadata" ]; then
      rm "$dir/refuse-metadata"; echo "refused" >&2; exit 1
    fi
    i="$(find_issue "$4")" || exit 1
    echo "$3 ${i##*/} $6" >> "$dir/writes"
    case "$3" in
      set)
        printf '%s' "$8" > "$i/meta-$6"
        if [ "$6" = steprail.branch ] && [ -f "$dir/race" ]; then
          other="$dir/issues/$(cat "$dir/race")"
          rm "$dir/race"
          printf '%s' "$8" > "$other/meta-steprail.branch"
          cp "$i/meta-steprail.repository" "$other/"
        fi ;;
      delete) rm -f "$i/meta-$6" ;;
    esac ;;
  "issue comment")
    [ "$3" = add ] || { echo "unexpected: $*" >&2; exit 1; }
    if [ -f "$dir/refuse-comment" ]; then
      rm "$dir/refuse-comment"; cat > /dev/null; echo "refused" >&2; exit 1
    fi
    i="$(find_issue "$4")" || exit 1
    key=''; [ "$6" = --idempotency-key ] && key="$7"
    if [ -n "$key" ] && grep -qx -- "$key" "$dir/keys" 2>/dev/null; then
      cat > /dev/null
    else
      [ -z "$key" ] || echo "$key" >> "$dir/keys"
      n=$(( $(ls "$i" | grep -c '^comment-') + 1 ))
      cat > "$i/comment-$n"
    fi
    printf '{"id": "c-1", "revision": 1}' ;;
  "issue timeline") echo '[]' ;;
  "issue-status list")
    printf '['
    sep=''
    for status in backlog todo in_progress in_review blocked done cancelled; do
      printf '%s{"key": "%s", "category": "%s"}' "$sep" "$status" "$status"
      sep=', '
    done
    printf ']' ;;
  "project list") cat "$dir/projects" ;;
  "workspace member") cat "$dir/members" ;;
  "project resource") cat "$dir/resources-$4" 2>/dev/null || echo '[]' ;;
  *) echo "unexpected: $*" >&2; exit 1 ;;
esac
"#;

    pub(crate) const BRANCH: &str = "feature/sign-in";

    /// A checkout on [`BRANCH`] cloned from a remote whose default branch is `main`, and the fake
    /// `multica` beside it, whose project `project-3` lists the remote and `project-4` does not, and
    /// whose members are Kim and Lee.
    pub(crate) struct Board {
        pub(crate) root: tempfile::TempDir,
        pub(crate) work: PathBuf,
        pub(crate) git: Git,
        pub(crate) multica: Multica,
    }

    pub(crate) fn git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    impl Board {
        pub(crate) fn new() -> Self {
            let root = tempfile::tempdir().unwrap();
            let dir = root.path();
            git(
                dir,
                &[
                    "init",
                    "--quiet",
                    "--bare",
                    "--initial-branch=main",
                    "remote.git",
                ],
            );
            git(dir, &["clone", "--quiet", "remote.git", "work"]);
            let work = dir.join("work");
            fs::write(work.join("steprail.toml"), "version = 0\n").unwrap();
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
            git(&work, &["switch", "--quiet", "--create", BRANCH]);
            let url = git(&work, &["remote", "get-url", "origin"]);
            fs::write(
                dir.join("projects"),
                r#"[{"id": "project-3", "title": "App", "visibility": "workspace"}, {"id": "project-4", "title": "Billing", "visibility": "workspace"}]"#,
            )
            .unwrap();
            fs::write(
                dir.join("resources-project-3"),
                format!(
                    r#"[{{"resource_type": "github_repo", "resource_ref": {{"url": "{url}"}}}}]"#
                ),
            )
            .unwrap();
            fs::write(
                dir.join("members"),
                r#"[{"user_id": "user-kim", "name": "Kim"}, {"user_id": "user-lee", "name": "Lee"}]"#,
            )
            .unwrap();
            fs::create_dir(dir.join("issues")).unwrap();
            let multica = dir.join("multica");
            fs::write(&multica, FAKE_MULTICA).unwrap();
            fs::set_permissions(&multica, fs::Permissions::from_mode(0o755)).unwrap();
            Self {
                git: Git::discover(&work).unwrap(),
                multica: Multica::new(multica),
                work,
                root,
            }
        }

        /// Adds the issue `APP-<number>` of `project-3` in `status`, recording `branch` in the
        /// checkout's repository when one is given.
        pub(crate) fn issue(&self, number: u32, status: &str, branch: Option<&str>) {
            let issue = self.root.path().join(format!("issues/issue-{number}"));
            fs::create_dir(&issue).unwrap();
            fs::write(issue.join("key"), format!("APP-{number}")).unwrap();
            fs::write(issue.join("number"), number.to_string()).unwrap();
            fs::write(issue.join("title"), "Sign-in").unwrap();
            fs::write(issue.join("status"), status).unwrap();
            fs::write(issue.join("project"), "project-3").unwrap();
            if let Some(branch) = branch {
                fs::write(issue.join("meta-steprail.branch"), branch).unwrap();
                fs::write(
                    issue.join("meta-steprail.repository"),
                    self.git.repository().unwrap().as_str(),
                )
                .unwrap();
            }
        }

        /// What the issue `APP-<number>` keeps in `file`, if anything.
        pub(crate) fn read(&self, number: u32, file: &str) -> Option<String> {
            fs::read_to_string(
                self.root
                    .path()
                    .join(format!("issues/issue-{number}/{file}")),
            )
            .ok()
        }

        fn comments(&self, number: u32) -> Vec<String> {
            (1..)
                .map_while(|n| self.read(number, &format!("comment-{n}")))
                .collect()
        }

        pub(crate) fn writes(&self) -> String {
            fs::read_to_string(self.root.path().join("writes")).unwrap_or_default()
        }

        pub(crate) fn calls(&self) -> String {
            fs::read_to_string(self.root.path().join("calls")).unwrap_or_default()
        }

        fn run(&self, call: &Call) -> Result<Outcome, WorkError> {
            run(&self.git, &self.multica, call, now())
        }

        fn worked(&self, call: &Call) -> Worked {
            match self.run(call).unwrap() {
                Outcome::Worked(worked) => *worked,
                skipped @ Outcome::Skipped(_) => panic!("{skipped}"),
            }
        }
    }

    pub(crate) fn now() -> Timestamp {
        "2026-12-06T10:00:00Z".parse().unwrap()
    }

    fn call(verb: Verb) -> Call {
        Call {
            verb,
            expected_branch: None,
            message: None,
            commit: None,
        }
    }

    fn start(start: Start) -> Call {
        call(Verb::Start(start))
    }

    fn status(key: &str) -> StatusKey {
        StatusKey::from(key)
    }

    #[test]
    fn start_creates_the_issue_of_a_branch_once_in_the_one_project_listing_the_repository() {
        let board = Board::new();
        let starting = |assignee: &str| {
            start(Start {
                title: Some("Sign-in".to_owned()),
                description: Some("People sign in with a passkey.".to_owned()),
                assignee: Some(assignee.to_owned()),
                ..Start::default()
            })
        };

        let outcome = board.run(&starting("kim")).unwrap();
        assert_eq!(
            outcome.to_string(),
            "Created APP-20 in `in_progress`. Assigned it to Kim. Its comment is on the issue."
        );
        assert_eq!(
            outcome.reported(),
            WorkOutcome::Created {
                issue: WorkedIssue {
                    issue: "APP-20".to_owned(),
                    project: Some("project-3".to_owned()),
                    status: "in_progress".to_owned(),
                    commented: true,
                }
            }
        );
        assert_eq!(
            [
                "status",
                "project",
                "description",
                "pr-auto-complete",
                "assignee",
                "meta-steprail.branch"
            ]
            .map(|file| board.read(20, file)),
            [
                "in_progress",
                "project-3",
                "People sign in with a passkey.",
                "off",
                "user-kim",
                BRANCH
            ]
            .map(|text| Some(text.to_owned()))
        );
        let comments = board.comments(20);
        assert_eq!(comments.len(), 1);
        assert!(comments[0].contains("작업을 진행합니다."), "{comments:?}");
        assert_eq!(
            comments[0],
            format!("작업을 진행합니다.\n\n{}", marker::block(KIND, "version=0"))
        );

        let writes = board.writes();
        let again = board.worked(&starting("lee"));
        assert_eq!(
            (
                again.key.as_ref(),
                again.change,
                again.comment.is_some(),
                again.assigned
            ),
            ("APP-20", Change::Unchanged, false, None)
        );
        assert_eq!(board.read(20, "assignee").as_deref(), Some("user-kim"));
        assert_eq!(board.writes(), writes);
        assert_eq!(board.comments(20).len(), 1);
        assert!(!board.calls().contains("issue update"), "{}", board.calls());
    }

    #[test]
    fn start_assigns_a_linked_issue_only_while_it_has_no_assignee_and_names_no_member_by_guess() {
        let board = Board::new();
        board.issue(7, "todo", Some(BRANCH));
        let assigning = |assignee: &str| {
            start(Start {
                assignee: Some(assignee.to_owned()),
                ..Start::default()
            })
        };

        assert!(matches!(
            board.run(&assigning("Le")),
            Err(WorkError::Multica(MulticaError::NoMemberNamed { .. }))
        ));
        assert_eq!(board.writes(), "");
        assert_eq!(board.read(7, "assignee"), None);

        let outcome = board.run(&assigning("lee")).unwrap();
        assert_eq!(
            outcome.to_string(),
            "Moved APP-7 from `todo` to `in_progress`. Assigned it to Lee. Its comment is on the issue."
        );
        assert_eq!(board.read(7, "assignee").as_deref(), Some("user-lee"));
        assert_eq!(board.worked(&assigning("kim")).assigned, None);
        assert_eq!(board.read(7, "assignee").as_deref(), Some("user-lee"));
    }

    fn creations(board: &Board) -> usize {
        board.calls().matches("issue create").count()
    }

    /// Makes `APP-<number>` the issue of the roadmap item `key`, known also by `refs`.
    fn item(board: &Board, number: u32, key: &str, refs: &str) {
        board.issue(number, "todo", None);
        let issue = board.root.path().join(format!("issues/issue-{number}"));
        fs::write(issue.join("title"), key).unwrap();
        fs::write(issue.join("meta-steprail.roadmap_item"), key).unwrap();
        fs::write(issue.join("meta-steprail.roadmap_refs"), refs).unwrap();
        fs::write(
            issue.join("meta-steprail.repository"),
            board.git.repository().unwrap().as_str(),
        )
        .unwrap();
    }

    #[test]
    fn start_under_a_roadmap_item_creates_a_sub_issue_of_its_issue_and_starts_that_once() {
        let board = Board::new();
        item(&board, 5, "sign-in", r#"["plan-auth"]"#);
        item(&board, 6, "reset", r#"["plan-auth"]"#);
        let under = |parent: &str| {
            start(Start {
                title: Some("Sign-in form".to_owned()),
                parent: Some(parent.to_owned()),
                ..Start::default()
            })
        };

        for (parent, refused) in [
            (
                "plan-auth",
                "`plan-auth` is the key or a ref of several roadmap items, whose issues are APP-5, APP-6",
            ),
            (
                "export",
                "no unfinished issue of this repository keeps a roadmap item whose key or ref is `export`",
            ),
        ] {
            let error = board.run(&under(parent)).unwrap_err().to_string();
            assert!(error.starts_with(refused), "{error}");
        }
        assert_eq!(board.writes(), "");

        let created = board.run(&under("sign-in")).unwrap();
        assert!(
            created
                .to_string()
                .ends_with("Moved its roadmap item's issue APP-5 to `in_progress`. Its comment is on the issue."),
            "{created}"
        );
        assert_eq!(
            [
                board.read(20, "parent"),
                board.read(20, "project"),
                board.read(5, "status"),
            ],
            [
                Some("issue-5".to_owned()),
                Some("project-3".to_owned()),
                Some("in_progress".to_owned())
            ]
        );
        let again = board.worked(&under("sign-in"));
        assert_eq!((again.change, again.moved_item), (Change::Unchanged, None));

        let refused = board.run(&under("reset")).unwrap_err();
        assert!(
            matches!(refused, WorkError::NotUnderItem { .. }),
            "{refused}"
        );
    }

    #[test]
    fn a_start_stopped_before_recording_the_branch_of_its_issue_is_finished_by_the_next_one() {
        let board = Board::new();
        let creating = start(Start {
            title: Some("Sign-in".to_owned()),
            ..Start::default()
        });
        fs::write(board.root.path().join("refuse-metadata"), "").unwrap();
        assert!(matches!(
            board.run(&creating),
            Err(WorkError::Unrecorded { .. })
        ));
        assert_eq!(
            [
                board.read(20, "status"),
                board.read(20, "meta-steprail.branch")
            ],
            [Some("in_progress".to_owned()), None]
        );

        let finished = board.worked(&start(Start::default()));
        assert_eq!(
            (finished.key.as_ref(), finished.change),
            ("APP-20", Change::Created)
        );
        assert_eq!(
            board.read(20, "meta-steprail.branch").as_deref(),
            Some(BRANCH)
        );
        assert_eq!(creations(&board), 1);
        assert_eq!(board.worked(&creating).change, Change::Unchanged);
    }

    #[test]
    fn landing_the_last_sub_issue_of_an_item_the_roadmap_no_longer_plans_closes_its_issue() {
        let board = Board::new();
        item(&board, 5, "sign-in", "[]");
        let issues = board.root.path().join("issues");
        let left = issues.join("issue-5/meta-steprail.roadmap_left");
        fs::write(&left, "2026-12-06T09:00:00Z").unwrap();
        board.issue(7, "in_progress", Some(BRANCH));
        board.issue(8, "in_progress", Some("feature/reset"));
        for number in [7, 8] {
            fs::write(issues.join(format!("issue-{number}/parent")), "issue-5").unwrap();
        }
        let land = call(Verb::Land { pull_request: None });

        assert_eq!(board.worked(&land).closed_item, None);
        fs::write(issues.join("issue-8/status"), "done").unwrap();
        fs::remove_file(&left).unwrap();
        assert_eq!(board.worked(&land).closed_item, None);
        assert_eq!(board.read(5, "status").as_deref(), Some("todo"));

        fs::write(&left, "2026-12-06T09:00:00Z").unwrap();
        let landed = board.run(&land).unwrap();
        assert!(
            landed.to_string().ends_with(
                "Moved its roadmap item's issue APP-5 to `done`: the roadmap no longer plans the item and every sub-issue of it is finished."
            ),
            "{landed}"
        );
        assert_eq!(board.read(5, "status").as_deref(), Some("done"));
    }

    #[test]
    fn a_stopped_start_is_finished_only_by_one_asking_for_the_project_and_item_its_issue_is_in() {
        let board = Board::new();
        item(&board, 5, "sign-in", "[]");
        item(&board, 6, "reset", "[]");
        let titled = |parent: Option<&str>, project: Option<&str>| {
            start(Start {
                title: Some("Sign-in form".to_owned()),
                parent: parent.map(str::to_owned),
                project: project.map(str::to_owned),
                ..Start::default()
            })
        };
        fs::write(board.root.path().join("refuse-metadata"), "").unwrap();
        assert!(matches!(
            board.run(&titled(Some("sign-in"), None)),
            Err(WorkError::Unrecorded { .. })
        ));
        let stopped = board.writes();

        for (asked, refused) in [
            (
                titled(Some("reset"), None),
                "APP-20 is not a sub-issue of APP-6",
            ),
            (
                titled(None, Some("Billing")),
                "APP-20 is in project-3, not in the project --project names",
            ),
        ] {
            let error = board.run(&asked).unwrap_err();
            assert!(
                matches!(error, WorkError::NotAdoptable { .. })
                    && error.to_string().contains(refused),
                "{error}"
            );
        }
        assert_eq!(board.writes(), stopped);

        let finished = board.worked(&titled(Some("sign-in"), None));
        assert_eq!(
            (
                finished.key.as_ref(),
                finished.change,
                finished.moved_item.as_ref().map(AsRef::as_ref)
            ),
            ("APP-20", Change::Created, Some("APP-5"))
        );
        assert_eq!(
            board.read(20, "meta-steprail.branch").as_deref(),
            Some(BRANCH)
        );
    }

    #[test]
    fn a_checkout_that_cannot_keep_the_receipt_still_creates_the_issue_and_records_the_branch() {
        let board = Board::new();
        let receipts = board.work.join(".git/steprail/work-start");
        fs::create_dir_all(&receipts).unwrap();
        fs::set_permissions(&receipts, fs::Permissions::from_mode(0o555)).unwrap();

        let created = board.worked(&start(Start {
            title: Some("Sign-in".to_owned()),
            ..Start::default()
        }));
        fs::set_permissions(&receipts, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            (created.key.as_ref(), created.change),
            ("APP-20", Change::Created)
        );
        assert_eq!(
            board.read(20, "meta-steprail.branch").as_deref(),
            Some(BRANCH)
        );
    }

    #[test]
    fn an_issue_a_stopped_start_left_is_not_taken_up_once_a_person_ended_it() {
        let board = Board::new();
        let creating = start(Start {
            title: Some("Sign-in".to_owned()),
            ..Start::default()
        });
        fs::write(board.root.path().join("refuse-metadata"), "").unwrap();
        assert!(board.run(&creating).is_err());
        fs::write(
            board.root.path().join("issues/issue-20/status"),
            "cancelled",
        )
        .unwrap();

        let created = board.worked(&creating);
        assert_eq!(
            (created.key.as_ref(), created.change),
            ("APP-21", Change::Created)
        );
        assert_eq!(board.read(20, "meta-steprail.branch"), None);
    }

    #[test]
    fn a_start_stopped_before_multica_answered_is_followed_by_no_second_issue() {
        let board = Board::new();
        let creating = start(Start {
            title: Some("Sign-in".to_owned()),
            ..Start::default()
        });
        fs::write(board.root.path().join("drop-create-answer"), "").unwrap();
        assert!(matches!(
            board.run(&creating),
            Err(WorkError::NotCreated { .. })
        ));
        let refused = board.run(&creating).unwrap_err().to_string();
        assert!(
            refused.contains("Active duplicate issue exists: APP-20 Sign-in")
                && refused.contains("steprail work start --issue <key>"),
            "{refused}"
        );
        assert_eq!(board.read(21, "key"), None);

        let linked = board.worked(&start(Start {
            issue: Some("APP-20".to_owned()),
            ..Start::default()
        }));
        assert_eq!(linked.key.as_ref(), "APP-20");
        assert_eq!(board.worked(&creating).change, Change::Unchanged);

        // Once that issue lands, the branch starts a new one.
        board.worked(&call(Verb::Land { pull_request: None }));
        assert_eq!(board.worked(&creating).key.as_ref(), "APP-21");
    }

    fn headlines(comments: &[String]) -> Vec<&str> {
        comments
            .iter()
            .map(|comment| comment.lines().next().unwrap())
            .collect()
    }

    fn moves(statuses: &[&str]) -> String {
        statuses.iter().fold(String::new(), |mut moves, status| {
            let _ = writeln!(moves, "status issue-7 {status}");
            moves
        })
    }

    #[test]
    fn a_branch_used_again_after_its_issues_ended_gets_an_issue_for_the_work_on_it_now() {
        let board = Board::new();
        board.issue(3, "done", Some(BRANCH));
        board.issue(5, "cancelled", Some(BRANCH));
        let review = call(Verb::Review {
            round: None,
            pull_request: None,
        });
        assert_eq!(
            board.run(&review).unwrap().reported(),
            WorkOutcome::Skipped(WorkSkip::SeveralFinished {
                branch: BRANCH.to_owned(),
                issues: vec!["APP-3".to_owned(), "APP-5".to_owned()],
            })
        );
        assert_eq!(board.writes(), "");

        let outcome = board
            .run(&start(Start {
                title: Some("Sign-in".to_owned()),
                ..Start::default()
            }))
            .unwrap();
        assert_eq!(
            outcome.to_string(),
            "Created APP-20 in `in_progress`. Its comment is on the issue."
        );
        assert_eq!(
            board.read(20, "meta-steprail.branch").as_deref(),
            Some(BRANCH)
        );
        board.worked(&review);
        assert_eq!(board.read(20, "status").as_deref(), Some("in_review"));
        assert_eq!(board.read(3, "status").as_deref(), Some("done"));
        assert_eq!(board.read(5, "status").as_deref(), Some("cancelled"));
    }

    #[test]
    fn a_stage_moves_the_status_once_and_leaves_its_comment_once_for_the_same_values() {
        let board = Board::new();
        board.issue(7, "todo", Some(BRANCH));
        fs::write(board.root.path().join("refuse-comment"), "").unwrap();
        assert!(board.run(&start(Start::default())).is_err());
        assert_eq!(board.read(7, "status").as_deref(), Some("todo"));

        let started = board.worked(&start(Start::default()));
        assert_eq!(
            started.change,
            Change::Moved {
                from: status("todo")
            }
        );
        let review = Call {
            commit: Some("abc1234".to_owned()),
            ..call(Verb::Review {
                round: Some(1),
                pull_request: None,
            })
        };
        let reviewed = board.worked(&review);
        assert_eq!(
            (reviewed.change, reviewed.status),
            (
                Change::Moved {
                    from: status("in_progress")
                },
                status("in_review")
            )
        );
        board.worked(&review);
        let linked = board.worked(&call(Verb::Review {
            round: Some(1),
            pull_request: Some("https://git.example.com/app/pull/7".to_owned()),
        }));
        assert_eq!(linked.change, Change::Unchanged);
        let fixing = board.worked(&Call {
            message: Some("리뷰가 요청한 대로 오류 문구를 고칩니다.".to_owned()),
            ..start(Start::default())
        });
        assert_eq!(
            fixing.change,
            Change::Moved {
                from: status("in_review")
            }
        );

        let comments = board.comments(7);
        assert_eq!(
            headlines(&comments),
            [
                "작업을 진행합니다.",
                "1차 리뷰를 기다립니다.",
                "1차 리뷰를 기다립니다.",
                "작업을 진행합니다.",
            ],
            "{comments:#?}"
        );
        assert!(comments[1].contains("- 커밋: `abc1234`"), "{comments:#?}");
        assert!(
            comments[2].contains("- 풀 리퀘스트: https://git.example.com/app/pull/7"),
            "{comments:#?}"
        );
        assert!(
            comments[3].contains("리뷰가 요청한 대로 오류 문구를 고칩니다."),
            "{comments:#?}"
        );
        assert_eq!(
            board.writes(),
            moves(&["in_progress", "in_review", "in_progress"])
        );
    }

    #[test]
    fn a_wait_adds_its_blocker_once_and_a_return_with_nothing_new_moves_without_a_second_comment() {
        let board = Board::new();
        board.issue(7, "todo", Some(BRANCH));
        board.worked(&start(Start::default()));

        let wait = Call {
            message: Some("결제 API 계약이 확정되기를".to_owned()),
            ..call(Verb::Wait {
                on: vec![IssueKey::from("APP-5")],
            })
        };
        board.worked(&wait);
        board.worked(&wait);
        assert_eq!(board.read(7, "blocked-by").as_deref(), Some("APP-5\n"));
        let noted = board.worked(&Call {
            message: Some("결제 팀과 범위를 다시 맞췄습니다.".to_owned()),
            ..call(Verb::Note)
        });
        assert_eq!(
            (noted.change, noted.status),
            (Change::Unchanged, status("blocked"))
        );
        // The status moves, and the comment is the first start's, which the issue holds already.
        let resumed = board.worked(&start(Start::default()));
        assert_eq!(
            (resumed.change, resumed.comment.is_some()),
            (
                Change::Moved {
                    from: status("blocked")
                },
                true
            )
        );

        let comments = board.comments(7);
        assert_eq!(
            headlines(&comments),
            [
                "작업을 진행합니다.",
                "기다립니다: 결제 API 계약이 확정되기를",
                "결제 팀과 범위를 다시 맞췄습니다.",
            ],
            "{comments:#?}"
        );
        assert!(
            comments[1].contains("- 기다리는 이슈: APP-5"),
            "{comments:#?}"
        );
        assert_eq!(
            board.writes(),
            moves(&["in_progress", "blocked", "in_progress"])
        );
    }

    #[test]
    fn land_withdraws_the_snapshot_before_the_issue_is_done_and_landing_again_writes_nothing() {
        let board = Board::new();
        board.issue(7, "in_review", Some(BRANCH));
        fs::write(board.work.join("form.txt"), "form").unwrap();
        publish::publish(
            &board.git,
            &board.multica,
            &Publishing::Work {
                valid_for: SignedDuration::from_mins(20),
                issue: None,
                take_over: false,
            },
            None,
            now(),
        )
        .unwrap();
        assert!(board.read(7, "meta-steprail.snapshot").is_some());
        let published = board.writes();

        let landed = board.worked(&call(Verb::Land { pull_request: None }));
        assert_eq!(
            (landed.change, landed.comment.is_some()),
            (
                Change::Moved {
                    from: status("in_review")
                },
                true
            )
        );
        assert_eq!(
            board.writes().strip_prefix(&published),
            Some("delete issue-7 steprail.snapshot\nstatus issue-7 done\n")
        );
        assert_eq!(board.comments(7).len(), 1);

        let landed_again = board.worked(&call(Verb::Land { pull_request: None }));
        assert_eq!(
            (landed_again.change, landed_again.comment.is_some()),
            (Change::Unchanged, false)
        );
        assert_eq!(
            board.writes().strip_prefix(&published),
            Some("delete issue-7 steprail.snapshot\nstatus issue-7 done\n")
        );
    }

    #[test]
    fn a_verb_leaves_an_issue_a_person_parked_in_backlog_where_it_is_and_says_so() {
        let board = Board::new();
        board.issue(7, "backlog", Some(BRANCH));

        let outcome = board.run(&call(Verb::Review {
            round: None,
            pull_request: None,
        }));
        assert_eq!(
            outcome.unwrap().to_string(),
            "APP-7 stays in `backlog`: moving it out is a member's to make."
        );
        assert_eq!(board.writes(), "");
        assert_eq!(board.comments(7).len(), 0);
    }

    #[test]
    fn start_moves_a_named_issue_from_another_branch_only_when_asked_and_never_out_of_its_project()
    {
        let board = Board::new();
        board.issue(7, "todo", Some("feature/old"));
        let named = |rebind, project: Option<&str>| {
            start(Start {
                issue: Some("APP-7".to_owned()),
                rebind,
                project: project.map(str::to_owned),
                ..Start::default()
            })
        };

        assert!(matches!(
            board.run(&named(false, None)),
            Err(WorkError::Branch(BranchError::Differs { .. }))
        ));
        assert!(matches!(
            board.run(&named(true, Some("Billing"))),
            Err(WorkError::OtherProject { .. })
        ));
        assert_eq!(board.writes(), "");

        let outcome = board.run(&named(true, Some("App"))).unwrap();
        assert_eq!(
            outcome.to_string(),
            "APP-7 records the branch `feature/sign-in` now, in place of `feature/old`. Moved APP-7 from `todo` to `in_progress`. Its comment is on the issue."
        );
        assert_eq!(
            ["meta-steprail.branch", "pr-auto-complete"].map(|file| board.read(7, file)),
            [Some(BRANCH.to_owned()), Some("off".to_owned())]
        );
        let comments = board.comments(7);
        assert!(
            comments[0].contains("- 브랜치: `feature/old`에서 `feature/sign-in`로 옮겼습니다."),
            "{comments:#?}"
        );
    }

    #[test]
    fn a_start_that_loses_the_branch_to_an_issue_recording_it_at_once_cancels_the_issue_it_made() {
        let board = Board::new();
        board.issue(3, "in_progress", None);
        // Multica creates one of two issues with the same title, so the two checkouts gave others.
        fs::write(
            board.root.path().join("issues/issue-3/title"),
            "Sign-in form",
        )
        .unwrap();
        fs::write(board.root.path().join("race"), "issue-3").unwrap();

        let worked = board.worked(&start(Start {
            title: Some("Sign-in".to_owned()),
            ..Start::default()
        }));
        assert_eq!(
            (worked.key.as_ref(), worked.change),
            ("APP-3", Change::Unchanged)
        );
        assert_eq!(
            [
                board.read(20, "status"),
                board.read(20, "meta-steprail.branch"),
                board.read(3, "meta-steprail.branch"),
            ],
            [Some("cancelled".to_owned()), None, Some(BRANCH.to_owned())]
        );
    }

    #[test]
    fn a_start_that_loses_the_branch_leaves_the_issue_it_made_where_a_member_parked_it_and_says_so()
    {
        let board = Board::new();
        board.issue(3, "in_progress", None);
        fs::write(
            board.root.path().join("issues/issue-3/title"),
            "Sign-in form",
        )
        .unwrap();
        fs::write(board.root.path().join("refuse-metadata"), "").unwrap();
        assert!(matches!(
            board.run(&start(Start {
                title: Some("Sign-in".to_owned()),
                ..Start::default()
            })),
            Err(WorkError::Unrecorded { .. })
        ));
        fs::write(board.root.path().join("issues/issue-20/status"), "backlog").unwrap();
        fs::write(board.root.path().join("race"), "issue-3").unwrap();

        let error = board.run(&start(Start::default())).unwrap_err();
        assert!(
            matches!(error, WorkError::DuplicateStays { .. })
                && error.to_string().contains("APP-20 stays in `backlog`"),
            "{error}"
        );
        assert_eq!(
            [
                board.read(20, "status"),
                board.read(20, "meta-steprail.branch"),
                board.read(3, "meta-steprail.branch"),
            ],
            [Some("backlog".to_owned()), None, Some(BRANCH.to_owned())]
        );
        assert_eq!(board.worked(&start(Start::default())).key.as_ref(), "APP-3");
    }

    #[test]
    fn a_call_writes_nothing_off_the_branch_it_expects_on_no_branch_or_while_another_holds_the_worktree()
     {
        let board = Board::new();
        board.issue(7, "todo", Some(BRANCH));
        let review = |expected: Option<&str>| Call {
            expected_branch: expected.map(str::to_owned),
            ..call(Verb::Review {
                round: None,
                pull_request: None,
            })
        };
        let skipped = |call: &Call| match board.run(call).unwrap() {
            Outcome::Skipped(skip) => skip,
            Outcome::Worked(worked) => panic!("{worked:?}"),
        };

        assert_eq!(
            skipped(&review(Some("feature/other"))),
            Skip::OtherBranch {
                expected: "feature/other".to_owned(),
                current: BRANCH.to_owned()
            }
        );
        let held = publish::hold(&board.git).unwrap();
        assert_eq!(skipped(&review(None)), Skip::Busy);
        drop(held);
        git(
            &board.work,
            &["switch", "--quiet", "--create", "feature/unlinked"],
        );
        assert_eq!(
            skipped(&review(None)),
            Skip::NoIssue {
                branch: "feature/unlinked".to_owned()
            }
        );
        git(&board.work, &["switch", "--quiet", "--detach"]);
        assert_eq!(skipped(&review(None)), Skip::Detached);
        assert_eq!(board.writes(), "");
        assert_eq!(board.read(7, "status").as_deref(), Some("todo"));
    }
}
