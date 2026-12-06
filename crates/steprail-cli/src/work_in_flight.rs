//! The work in flight: the unfinished issues of an issue's project and those of any project that
//! record its checkout's repository, each with what its branch changed and, when asked, its latest
//! plan revision, and the other unfinished issues that a blocker ties to it. Gathered only when a step tool needs it, since it reads Multica and
//! the remote once per call. Who works on what is Multica's assignment; nothing here is kept
//! between calls.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use jiff::Timestamp;

use steprail_multica::{
    Assignee, Dependent, Issue, IssueId, IssueKey, IssueScope, Multica, MulticaError, ProjectId,
    RepositoryIdentity, StatusCatalog, StatusCategory,
};

use crate::base_commit::Base;
use crate::git::{Git, GitError};
use crate::issue_branch;
use crate::plan_revision::{self, PlanRevision};
use crate::planned_scopes::Planned;
use crate::scope_notice::{self, Named, SharedScope};
use crate::snapshot::{PathsShown, Published, Scope, ScopesFrom};

pub(crate) mod doc;
pub(crate) mod workspace;

/// How many issues one gathering shows, most relevant first, when fewer than that overlap: every
/// overlapping issue is shown however many there are.
const SHOWN: usize = 20;
/// How many of an issue's changed paths it shows.
const PATHS_SHOWN: usize = 50;
/// How much of a plan it shows.
const PLAN_SHOWN: usize = 2_000;

/// The work in flight beside one issue.
#[derive(Debug)]
pub(crate) struct WorkInFlight {
    /// The issues shown: every one overlapping this one first, and those not started that record
    /// no branch last, each by priority, then by latest activity.
    pub(crate) shown: Vec<InFlight>,
    /// How many more unfinished issues were gathered.
    pub(crate) more: usize,
    /// The gathered issues, shown or not, whose changes nobody can tell.
    pub(crate) unknown: Unknown,
    /// The keys of the gathered issues, this one's included, to name a parent by.
    keys: BTreeMap<IssueId, IssueKey>,
    /// The project of the issue they were gathered beside, if it is in one.
    project: Option<ProjectId>,
}

impl Paths {
    /// What the recorded `branch` changed since it left `base_branch`, as far as `pushed`, the
    /// fetched branches the remote has, shows.
    fn of(
        git: &Git,
        branch: Result<Option<String>, String>,
        pushed: &Result<BTreeSet<String>, GitError>,
        base_branch: &str,
    ) -> Self {
        match (pushed, branch) {
            (_, Err(error)) => Self::Unreadable {
                branch: None,
                error,
            },
            (_, Ok(None)) => Self::NoBranch,
            (Err(error), Ok(Some(branch))) => Self::Unreadable {
                branch: Some(branch),
                error: error.to_string(),
            },
            (Ok(pushed), Ok(Some(branch))) if !pushed.contains(&branch) => {
                Self::NotPushed { branch }
            }
            (Ok(_), Ok(Some(branch))) => {
                match issue_branch::changed_paths(git, &branch, base_branch) {
                    Ok(paths) => Self::Changed { branch, paths },
                    Err(error) => Self::Unreadable {
                        branch: Some(branch),
                        error: error.to_string(),
                    },
                }
            }
        }
    }
}

/// The unfinished issues whose changes nobody can tell, by why.
#[derive(Debug, Default)]
pub(crate) struct Unknown {
    pub(crate) no_branch: Vec<IssueKey>,
    pub(crate) not_pushed: Vec<IssueKey>,
    /// Those whose branch is not pushed and whose snapshot withholds its paths.
    pub(crate) withheld: Vec<IssueKey>,
    /// Those whose branch is not pushed and whose snapshot expired.
    pub(crate) expired: Vec<IssueKey>,
    /// Those whose branch could not be read, or whose snapshot could not be read where no pushed
    /// branch tells their changes.
    pub(crate) unreadable: Vec<IssueKey>,
}

impl Unknown {
    /// Those of `gathered` whose changes nobody can tell.
    fn of(gathered: &[InFlight]) -> Self {
        let mut unknown = Self::default();
        for in_flight in gathered {
            let key = in_flight.issue.key.clone();
            match (&in_flight.paths, &in_flight.published) {
                (Paths::Changed { .. } | Paths::OtherRepository { .. }, _) => {}
                (_, Published::Current(snapshot))
                    if snapshot.paths_shown == PathsShown::Withheld =>
                {
                    unknown.withheld.push(key);
                }
                (_, Published::Current(_)) => {}
                (Paths::Unreadable { .. }, _) | (_, Published::Unreadable(_)) => {
                    unknown.unreadable.push(key);
                }
                (_, Published::Stale(_)) => unknown.expired.push(key),
                (Paths::NoBranch, _) => unknown.no_branch.push(key),
                (Paths::NotPushed { .. }, _) => unknown.not_pushed.push(key),
            }
        }
        unknown
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.no_branch.is_empty()
            && self.not_pushed.is_empty()
            && self.withheld.is_empty()
            && self.expired.is_empty()
            && self.unreadable.is_empty()
    }
}

/// One unfinished issue of the project.
#[derive(Debug)]
pub(crate) struct InFlight {
    pub(crate) issue: Issue,
    /// Its latest plan revision, when the gathering read plans.
    pub(crate) plan: LatestPlan,
    pub(crate) paths: Paths,
    /// What its checkout published of its work, pushed or not.
    pub(crate) published: Published,
    /// The paths both its work, pushed or published, and this issue's checkout changed.
    pub(crate) overlaps: Vec<String>,
    /// The scopes it and this issue both name, by their current snapshots or their planned scopes.
    pub(crate) shared: Vec<SharedScope>,
}

impl InFlight {
    /// `issue`, whose plan is not read yet, with the paths both its work, as its pushed branch and
    /// its snapshot while it holds have it, and this checkout (`own`) changed, and the scopes it
    /// names, by that snapshot or its planned scopes, that this issue names too (`ours`). An issue
    /// of another repository overlaps nothing, though it shares scopes, which a project names
    /// across its repositories.
    fn of(
        issue: Issue,
        paths: Paths,
        published: Published,
        own: &BTreeSet<String>,
        ours: &BTreeMap<Scope, Named>,
    ) -> Self {
        let pushed: &[String] = match &paths {
            Paths::Changed { paths, .. } => paths,
            Paths::NoBranch
            | Paths::NotPushed { .. }
            | Paths::OtherRepository { .. }
            | Paths::Unreadable { .. } => &[],
        };
        let published_paths: &[String] = match (&paths, &published) {
            (Paths::OtherRepository { .. }, _)
            | (_, Published::None | Published::Unreadable(_) | Published::Stale(_)) => &[],
            (_, Published::Current(snapshot)) => &snapshot.paths,
        };
        let overlaps: BTreeSet<String> = pushed
            .iter()
            .chain(published_paths)
            .filter(|path| own.contains(*path))
            .cloned()
            .collect();
        let current = match &published {
            Published::Current(snapshot) => Some(snapshot),
            Published::None | Published::Stale(_) | Published::Unreadable(_) => None,
        };
        let theirs = scope_notice::named(current, Planned::of(&issue).scopes());
        let shared = scope_notice::shared(ours, &theirs);
        Self {
            issue,
            plan: LatestPlan::NotRead,
            paths,
            published,
            overlaps: overlaps.into_iter().collect(),
            shared,
        }
    }

    /// Whether its work meets this issue's: a path both changed, or a scope both name.
    pub(crate) fn meets(&self) -> bool {
        !self.overlaps.is_empty() || !self.shared.is_empty()
    }

    /// Whether its work has not started: it is in a status not started yet and records no branch,
    /// as a roadmap item's issue is until its work begins.
    fn awaits_start(&self, catalog: &StatusCatalog) -> bool {
        matches!(self.paths, Paths::NoBranch)
            && catalog.category(&self.issue.status) == Some(&StatusCategory::Unstarted)
    }
}

#[derive(Debug)]
pub(crate) enum LatestPlan {
    NotRead,
    None,
    Latest(Box<PlanRevision>),
    Unreadable(String),
}

/// What an issue's branch changed, as far as the remote shows, with the branch it records.
#[derive(Debug)]
pub(crate) enum Paths {
    Changed {
        branch: String,
        paths: Vec<String>,
    },
    /// It records no branch yet, so what it changes is not known.
    NoBranch,
    /// Its branch is not on the remote yet, so what it changes is not known.
    NotPushed {
        branch: String,
    },
    /// It records its branch in another repository, whose paths are not this checkout's.
    OtherRepository {
        repository: RepositoryIdentity,
    },
    /// Its branch could not be read, or the remote could not.
    Unreadable {
        branch: Option<String>,
        error: String,
    },
}

/// The unfinished issues outside an issue's project that a blocker ties to it, each read by itself
/// with its latest plan revision. What their branches changed is not shown, since they may be in
/// another repository.
#[derive(Debug)]
pub(crate) struct Tied {
    /// Those the issue waits on.
    pub(crate) blockers: Vec<TiedIssue>,
    /// Those waiting on the issue, or `None` when Multica did not say which issues wait on it.
    pub(crate) dependents: Option<Vec<TiedIssue>>,
}

/// An issue a blocker ties to the one the work in flight is gathered beside.
#[derive(Debug)]
pub(crate) enum TiedIssue {
    /// Outside that issue's project, with its latest plan revision.
    Outside { issue: Box<Issue>, plan: LatestPlan },
    /// It could not be read, so whether it is outside the project is not known either.
    Unreadable {
        key: IssueKey,
        title: String,
        error: String,
    },
}

/// Why the work in flight could not be gathered.
#[derive(Debug, thiserror::Error)]
pub(crate) enum GatherError {
    #[error(transparent)]
    Multica(#[from] MulticaError),
    #[error(transparent)]
    Git(#[from] GitError),
}

/// Whether a gathering reads each issue's latest plan revision, one timeline per shown issue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Plans {
    Read,
    Skipped,
}

/// The unfinished issues of `issue`'s project, it included, and of any project that record
/// `repository`, each once.
pub(crate) fn beside(
    multica: &Multica,
    issue: &Issue,
    repository: &RepositoryIdentity,
    catalog: &StatusCatalog,
) -> Result<Vec<Issue>, MulticaError> {
    let unfinished = catalog.unfinished();
    let mut listed = match &issue.project {
        Some(project) => multica.issues(IssueScope::Project(project), &unfinished)?,
        None => Vec::new(),
    };
    for recording in issue_branch::recording(multica, repository, &unfinished)? {
        if !listed.iter().any(|listed| listed.id == recording.id) {
            listed.push(recording);
        }
    }
    Ok(listed)
}

/// Whether `other` is compared with `issue` for the paths and scopes they share: it is neither
/// `issue` nor its parent or one of its sub-issues, which break one piece of work down, such as a
/// roadmap item and the branches that carry it out.
pub(crate) fn compared(issue: &Issue, other: &Issue) -> bool {
    other.id != issue.id
        && other.parent.as_ref() != Some(&issue.id)
        && issue.parent.as_ref() != Some(&other.id)
}

/// The unfinished issues compared with `issue` ([`compared`]) of its project and of any project
/// that record the checkout's repository, with what their branches changed since they left the base branch beside
/// what this checkout changed since `base`.
pub(crate) fn gather(
    multica: &Multica,
    git: &Git,
    issue: &Issue,
    base: &Base,
    plans: Plans,
    now: Timestamp,
) -> Result<WorkInFlight, GatherError> {
    let repository = git.repository()?;
    let catalog = multica.status_catalog()?;
    let listed = beside(multica, issue, &repository, &catalog)?;
    let keys = listed
        .iter()
        .map(|listed| (listed.id.clone(), listed.key.clone()))
        .collect();
    let others: Vec<Issue> = listed
        .into_iter()
        .filter(|other| compared(issue, other))
        .collect();
    let base_branch = base.branch.name();
    let own: BTreeSet<String> = git.changed_since(&base.commit)?.into_iter().collect();
    let ours = match Published::of(issue, now) {
        Published::Current(ours) => Some(ours),
        Published::None | Published::Unreadable(_) | Published::Stale(_) => None,
    };
    let ours = scope_notice::named(ours.as_ref(), Planned::of(issue).scopes());
    let elsewhere: Vec<Option<RepositoryIdentity>> = others
        .iter()
        .map(|other| match issue_branch::recorded_repository(other) {
            Ok(Some(recorded)) if recorded != repository => Some(recorded),
            _ => None,
        })
        .collect();
    let branches: Vec<Result<Option<String>, String>> = others
        .iter()
        .zip(&elsewhere)
        .map(|(other, elsewhere)| match elsewhere {
            Some(_) => Ok(None),
            None => issue_branch::recorded(other)
                .map(|branch| branch.map(str::to_owned))
                .map_err(|error| error.to_string()),
        })
        .collect();
    let pushed = {
        let named: Vec<&str> = branches
            .iter()
            .filter_map(|branch| branch.as_ref().ok()?.as_deref())
            .collect();
        issue_branch::fetch_pushed(git, &named, base_branch)
    };
    let mut gathered: Vec<InFlight> = others
        .into_iter()
        .zip(branches.into_iter().zip(elsewhere))
        .map(|(other, (branch, elsewhere))| {
            let paths = match elsewhere {
                Some(repository) => Paths::OtherRepository { repository },
                None => Paths::of(git, branch, &pushed, base_branch),
            };
            let published = Published::of(&other, now);
            InFlight::of(other, paths, published, &own, &ours)
        })
        .collect();
    gathered.sort_by(|left, right| {
        right
            .meets()
            .cmp(&left.meets())
            .then_with(|| {
                left.awaits_start(&catalog)
                    .cmp(&right.awaits_start(&catalog))
            })
            .then_with(|| left.issue.priority.cmp(&right.issue.priority))
            .then_with(|| {
                right
                    .issue
                    .last_activity_at
                    .cmp(&left.issue.last_activity_at)
            })
    });
    let unknown = Unknown::of(&gathered);
    let meeting = gathered
        .iter()
        .filter(|in_flight| in_flight.meets())
        .count();
    let shown = SHOWN.max(meeting);
    let more = gathered.len().saturating_sub(shown);
    gathered.truncate(shown);
    if plans == Plans::Read {
        for in_flight in &mut gathered {
            in_flight.plan = latest_plan(multica, &in_flight.issue);
        }
    }
    Ok(WorkInFlight {
        shown: gathered,
        more,
        unknown,
        keys,
        project: issue.project.clone(),
    })
}

/// The unfinished issues outside `issue`'s project that it waits on or that wait on it, or every
/// such issue when it is in no project. An issue `gathered` already lists is not read again.
pub(crate) fn tied(multica: &Multica, issue: &Issue, gathered: &WorkInFlight) -> Tied {
    let read = |id: &IssueId, key: &IssueKey, title: &str| {
        if gathered.keys.contains_key(id) {
            return None;
        }
        match multica.issue(id.as_ref()) {
            Ok(other) if issue.project.is_some() && other.project == issue.project => None,
            Ok(other) => Some(TiedIssue::Outside {
                plan: latest_plan(multica, &other),
                issue: Box::new(other),
            }),
            Err(error) => Some(TiedIssue::Unreadable {
                key: key.clone(),
                title: title.to_owned(),
                error: error.to_string(),
            }),
        }
    };
    Tied {
        blockers: issue
            .blockers
            .iter()
            .filter(|blocker| !blocker.closed)
            .filter_map(|blocker| read(&blocker.issue, &blocker.key, &blocker.title))
            .collect(),
        dependents: issue.dependents.as_ref().map(|dependents| {
            dependents
                .iter()
                .filter(|dependent| !dependent.closed)
                .filter_map(
                    |Dependent {
                         issue, key, title, ..
                     }| read(issue, key, title),
                )
                .collect()
        }),
    }
}

fn latest_plan(multica: &Multica, issue: &Issue) -> LatestPlan {
    let timeline = match multica.timeline(&issue.id) {
        Ok(timeline) => timeline,
        Err(error) => return LatestPlan::Unreadable(error.to_string()),
    };
    match plan_revision::revisions(&timeline) {
        Ok(mut revisions) => revisions.pop().map_or(LatestPlan::None, |latest| {
            LatestPlan::Latest(Box::new(latest))
        }),
        Err(error) => LatestPlan::Unreadable(error.to_string()),
    }
}

impl WorkInFlight {
    /// The work in flight as the agent reads it before writing a plan.
    pub(crate) fn describe(&self) -> String {
        if self.shown.is_empty() {
            return "No other issue of this issue's project, or recording this checkout's repository, is unfinished.\n".to_owned();
        }
        let mut text = format!(
            "{} other unfinished issues of this issue's project or recording this checkout's repository{}, those overlapping this checkout's changes first and those not started that record no branch last, each by priority, then by latest activity:\n",
            self.shown.len() + self.more,
            if self.more > 0 {
                format!("; the first {} are shown", self.shown.len())
            } else {
                String::new()
            }
        );
        for in_flight in &self.shown {
            in_flight.describe(&self.keys, self.project.as_ref(), &mut text);
        }
        text
    }
}

impl InFlight {
    fn describe(
        &self,
        keys: &BTreeMap<IssueId, IssueKey>,
        project: Option<&ProjectId>,
        text: &mut String,
    ) {
        let issue = &self.issue;
        describe_issue(issue, text);
        if issue.project.as_ref() != project {
            text.push_str(" It is in another project and records this checkout's repository.");
        }
        if let Some(parent) = &issue.parent {
            let _ = match keys.get(parent) {
                Some(key) => write!(text, " A sub-issue of {key}"),
                None => write!(
                    text,
                    " A sub-issue of an issue that is finished or outside the project"
                ),
            };
            let _ = match issue.stage {
                Some(stage) => write!(text, ", in stage {stage}."),
                None => write!(text, "."),
            };
        }
        let waits: Vec<String> = issue
            .blockers
            .iter()
            .filter(|blocker| !blocker.closed)
            .map(|blocker| blocker.key.to_string())
            .collect();
        if !waits.is_empty() {
            let _ = write!(text, " It waits on {}.", waits.join(", "));
        }
        text.push('\n');
        self.describe_paths(text);
        describe_plan(&self.plan, &issue.key, text);
    }

    fn describe_paths(&self, text: &mut String) {
        let _ = match &self.paths {
            Paths::Changed { branch, paths } if paths.is_empty() => {
                writeln!(text, "  Its branch `{branch}` changes nothing yet.")
            }
            Paths::Changed { branch, paths } => {
                let shown: Vec<String> = paths
                    .iter()
                    .take(PATHS_SHOWN)
                    .map(|path| format!("`{path}`"))
                    .collect();
                writeln!(
                    text,
                    "  Its branch `{branch}` changed {} paths: {}{}",
                    paths.len(),
                    shown.join(", "),
                    if paths.len() > PATHS_SHOWN {
                        ", …"
                    } else {
                        ""
                    }
                )
            }
            Paths::NoBranch => {
                writeln!(
                    text,
                    "  It records no branch yet, so what it changes is not known."
                )
            }
            Paths::NotPushed { branch } => writeln!(
                text,
                "  Its branch `{branch}` is not pushed, so what it changes is not known."
            ),
            Paths::OtherRepository { repository } => writeln!(
                text,
                "  It records its branch in another repository, `{repository}`, so its paths are not compared with this checkout's."
            ),
            Paths::Unreadable {
                branch: Some(branch),
                error,
            } => writeln!(
                text,
                "  What its branch `{branch}` changed is not known: {error}"
            ),
            Paths::Unreadable {
                branch: None,
                error,
            } => writeln!(text, "  What its branch changed is not known: {error}"),
        };
        describe_published(&self.published, text);
        describe_planned(&Planned::of(&self.issue), text);
        if !self.overlaps.is_empty() {
            let overlaps: Vec<String> = self
                .overlaps
                .iter()
                .map(|path| format!("`{path}`"))
                .collect();
            let _ = writeln!(
                text,
                "  This checkout changed the same paths: {}",
                overlaps.join(", ")
            );
        }
        if !self.shared.is_empty() {
            let shared: Vec<String> = self
                .shared
                .iter()
                .map(|shared| {
                    format!(
                        "`{}` (first named here {}, there {})",
                        shared.scope, shared.here, shared.there
                    )
                })
                .collect();
            let _ = writeln!(
                text,
                "  This issue names the same scopes: {}",
                shared.join(", ")
            );
        }
    }
}

/// What an issue's checkout published, as a line under the issue.
fn describe_published(published: &Published, text: &mut String) {
    let snapshot = match published {
        Published::None => return,
        Published::Unreadable(error) => {
            let _ = writeln!(text, "  Its snapshot could not be read: {error}");
            return;
        }
        Published::Stale(snapshot) => {
            let _ = writeln!(
                text,
                "  Its checkout's snapshot expired at {}, so what it holds now is not known.",
                snapshot.valid_until
            );
            return;
        }
        Published::Current(snapshot) => snapshot,
    };
    let shown: Vec<String> = snapshot
        .paths
        .iter()
        .take(PATHS_SHOWN)
        .map(|path| format!("`{path}`"))
        .collect();
    let _ = write!(
        text,
        "  Its checkout published, until {}, {} changed paths",
        snapshot.valid_until, snapshot.paths_total
    );
    if snapshot.paths_shown == PathsShown::Withheld {
        let _ = write!(
            text,
            ", which its repository's contract keeps out of snapshots"
        );
    } else if snapshot.paths.len() < snapshot.paths_total {
        let _ = write!(
            text,
            ", of which the first {} fit in the snapshot",
            snapshot.paths.len()
        );
    }
    if !shown.is_empty() {
        let _ = write!(
            text,
            ": {}{}",
            shown.join(", "),
            if snapshot.paths.len() > PATHS_SHOWN {
                ", …"
            } else {
                ""
            }
        );
    }
    text.push('\n');
    if snapshot.scopes_from == ScopesFrom::NoCommand {
        let _ = writeln!(
            text,
            "  It names no scopes: the contract at its base commit declares no scopes command."
        );
    }
    if !snapshot.scopes.is_empty() {
        let scopes: Vec<String> = snapshot
            .scopes
            .iter()
            .map(|(scope, since)| format!("`{scope}` since {since}"))
            .collect();
        let _ = writeln!(text, "  Its scopes: {}", scopes.join(", "));
    }
}

/// The scopes an issue declared planned, as a line under the issue.
fn describe_planned(planned: &Planned, text: &mut String) {
    match planned {
        Planned::None => {}
        Planned::Unreadable(error) => {
            let _ = writeln!(text, "  Its planned scopes could not be read: {error}");
        }
        Planned::Declared(planned) => {
            let scopes: Vec<String> = planned
                .scopes
                .iter()
                .map(|(scope, since)| format!("`{scope}` since {since}"))
                .collect();
            let _ = writeln!(
                text,
                "  It plans to change these scopes: {}",
                scopes.join(", ")
            );
        }
    }
}

impl Tied {
    /// The tied issues as the agent reads them before writing a plan.
    pub(crate) fn describe(&self) -> String {
        let dependents = self.dependents.as_deref();
        if self.blockers.is_empty() && dependents.is_some_and(<[TiedIssue]>::is_empty) {
            return "Multica shows no unfinished issue outside this issue's project that waits on it or that it waits on.\n"
                .to_owned();
        }
        let mut sections = Vec::new();
        if !self.blockers.is_empty() || dependents.is_some_and(|dependents| !dependents.is_empty())
        {
            sections.push(
                "Outside this issue's project, a blocker ties it to these unfinished issues. What their branches changed is not shown, since they may be in another repository.\n"
                    .to_owned(),
            );
        }
        sections.push(if self.blockers.is_empty() {
            "Multica shows no unfinished issue outside this issue's project that it waits on.\n"
                .to_owned()
        } else {
            listed("This issue waits on:\n", &self.blockers)
        });
        sections.push(match dependents {
            None => "Multica did not say which issues wait on this one, so they are not shown.\n"
                .to_owned(),
            Some([]) => {
                "Multica shows no unfinished issue outside this issue's project waiting on it.\n"
                    .to_owned()
            }
            Some(dependents) => listed("Waiting on this issue:\n", dependents),
        });
        sections.join("\n")
    }
}

/// `heading` followed by `tied`, one issue after another.
fn listed(heading: &str, tied: &[TiedIssue]) -> String {
    let mut text = heading.to_owned();
    for tied in tied {
        tied.describe(&mut text);
    }
    text
}

impl TiedIssue {
    fn describe(&self, text: &mut String) {
        match self {
            Self::Outside { issue, plan } => {
                describe_issue(issue, text);
                let _ = match &issue.project {
                    Some(project) => writeln!(text, " In project `{project}`."),
                    None => writeln!(text, " In no project."),
                };
                describe_plan(plan, &issue.key, text);
            }
            Self::Unreadable { key, title, error } => {
                let _ = writeln!(text, "\n- {key} \"{title}\" could not be read: {error}");
            }
        }
    }
}

/// An issue's line: its key, title, status, priority and assignee, after a blank line.
fn describe_issue(issue: &Issue, text: &mut String) {
    let _ = write!(
        text,
        "\n- {} \"{}\": `{}`, priority {}, assigned to {}.",
        issue.key,
        issue.title,
        issue.status,
        issue.priority,
        match &issue.assignee {
            None => "nobody",
            Some(Assignee::Member(_)) => "a member",
            Some(Assignee::Agent(_)) => "an agent",
            Some(Assignee::Squad(_)) => "a squad",
            Some(Assignee::Other(_)) => "someone",
        }
    );
}

/// An issue's latest plan revision, indented under its line.
fn describe_plan(plan: &LatestPlan, key: &IssueKey, text: &mut String) {
    match plan {
        LatestPlan::NotRead => {}
        LatestPlan::None => text.push_str("  It has no plan revision.\n"),
        LatestPlan::Unreadable(error) => {
            let _ = writeln!(text, "  Its plan revisions cannot be read: {error}");
        }
        LatestPlan::Latest(revision) => {
            let plan: String = revision.plan.chars().take(PLAN_SHOWN).collect();
            let _ = writeln!(text, "  Plan revision {}:", revision.number);
            for line in plan.lines() {
                let _ = writeln!(text, "    {line}");
            }
            if revision.plan.chars().count() > PLAN_SHOWN {
                let _ = writeln!(
                    text,
                    "    … (the first {PLAN_SHOWN} characters; the whole plan is on {key})"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use steprail_multica::{IssueId, IssueKey, IssueNumber, Priority, StatusKey};

    use super::*;

    fn issue(number: u32, parent: Option<u32>) -> Issue {
        Issue {
            id: IssueId::from(format!("issue-{number}").as_str()),
            key: IssueKey::from(format!("APP-{number}").as_str()),
            number: IssueNumber::from(number),
            title: String::new(),
            description: String::new(),
            status: StatusKey::todo(),
            project: None,
            priority: Priority::None,
            assignee: None,
            parent: parent.map(|parent| IssueId::from(format!("issue-{parent}").as_str())),
            stage: None,
            blockers: Vec::new(),
            dependents: None,
            last_activity_at: None,
            metadata: std::collections::BTreeMap::new(),
        }
    }

    #[test]
    fn an_issue_is_compared_with_its_siblings_but_not_with_itself_its_parent_or_its_sub_issues() {
        let (item, branch, sibling, unrelated) = (
            issue(5, None),
            issue(20, Some(5)),
            issue(21, Some(5)),
            issue(7, None),
        );
        assert!(!compared(&branch, &branch));
        assert!(!compared(&branch, &item));
        assert!(!compared(&item, &branch));
        assert!(compared(&branch, &sibling));
        assert!(compared(&branch, &unrelated));
    }
}
