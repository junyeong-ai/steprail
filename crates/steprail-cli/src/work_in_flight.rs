//! The work in flight: the unfinished issues of an issue's project, each with what its branch
//! changed and, when asked, its latest plan revision. Gathered only when a step tool needs it,
//! since it reads Multica and the remote once per call. Who works on what is Multica's
//! assignment; nothing here is kept between calls.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use steprail_multica::{Assignee, Issue, IssueId, IssueKey, IssueScope, Multica, MulticaError};

use crate::git::{CommitSha, Git, GitError};
use crate::issue_branch;
use crate::plan_revision::{self, PlanRevision};

pub(crate) mod doc;
pub(crate) mod workspace;

/// How many issues one gathering shows, most relevant first.
const SHOWN: usize = 20;
/// How many of an issue's changed paths it shows.
const PATHS_SHOWN: usize = 50;
/// How much of a plan it shows.
const PLAN_SHOWN: usize = 2_000;

/// The work in flight beside one issue.
#[derive(Debug)]
pub(crate) struct WorkInFlight {
    /// The issues shown: those overlapping this one first, then by priority, then by latest
    /// activity.
    pub(crate) shown: Vec<InFlight>,
    /// How many more unfinished issues the project has.
    pub(crate) more: usize,
    /// How many of the project's unfinished issues, shown or not, have changes nobody can tell:
    /// a branch not pushed, or a remote that could not be read.
    pub(crate) unknown: usize,
    /// The keys of the project's unfinished issues, this one's included, to name a parent by.
    keys: BTreeMap<IssueId, IssueKey>,
}

/// One unfinished issue of the project.
#[derive(Debug)]
pub(crate) struct InFlight {
    pub(crate) issue: Issue,
    /// Its latest plan revision, when the gathering read plans.
    pub(crate) plan: LatestPlan,
    pub(crate) paths: Paths,
    /// The paths both its branch and this issue's checkout changed.
    pub(crate) overlaps: Vec<String>,
}

#[derive(Debug)]
pub(crate) enum LatestPlan {
    NotRead,
    None,
    Latest(Box<PlanRevision>),
    Unreadable(String),
}

/// What an issue's branch changed, as far as the remote shows.
#[derive(Debug)]
pub(crate) enum Paths {
    Changed(Vec<String>),
    /// Its branch is not on the remote yet, so what it changes is not known.
    NotPushed,
    /// The remote could not be read.
    Unknown(String),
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

/// The unfinished issues of `issue`'s project other than it, with what their branches changed
/// beside what this checkout changed since `base`, or `None` for an issue in no project.
pub(crate) fn gather(
    multica: &Multica,
    git: &Git,
    issue: &Issue,
    base: &CommitSha,
    plans: Plans,
) -> Result<Option<WorkInFlight>, GatherError> {
    let Some(project) = &issue.project else {
        return Ok(None);
    };
    let unfinished = multica.status_catalog()?.unfinished();
    let listed = multica.issues(IssueScope::Project(project), &unfinished)?;
    let keys = listed
        .iter()
        .map(|listed| (listed.id.clone(), listed.key.clone()))
        .collect();
    let others: Vec<Issue> = listed
        .into_iter()
        .filter(|other| other.id != issue.id)
        .collect();
    let own: BTreeSet<String> = git.changed_since(base)?.into_iter().collect();
    let pushed =
        issue_branch::fetch_pushed(git).map(|keys| keys.into_iter().collect::<BTreeSet<_>>());
    let mut gathered: Vec<InFlight> = others
        .into_iter()
        .map(|other| {
            let paths = match &pushed {
                Err(error) => Paths::Unknown(error.to_string()),
                Ok(keys) if !keys.contains(other.key.as_ref()) => Paths::NotPushed,
                Ok(_) => match issue_branch::changed_paths(git, other.key.as_ref()) {
                    Ok(changed) => Paths::Changed(changed),
                    Err(error) => Paths::Unknown(error.to_string()),
                },
            };
            let overlaps = match &paths {
                Paths::Changed(changed) => changed
                    .iter()
                    .filter(|path| own.contains(*path))
                    .cloned()
                    .collect(),
                Paths::NotPushed | Paths::Unknown(_) => Vec::new(),
            };
            InFlight {
                issue: other,
                plan: LatestPlan::NotRead,
                paths,
                overlaps,
            }
        })
        .collect();
    gathered.sort_by(|left, right| {
        left.overlaps
            .is_empty()
            .cmp(&right.overlaps.is_empty())
            .then_with(|| left.issue.priority.cmp(&right.issue.priority))
            .then_with(|| {
                right
                    .issue
                    .last_activity_at
                    .cmp(&left.issue.last_activity_at)
            })
    });
    let unknown = gathered
        .iter()
        .filter(|in_flight| !matches!(in_flight.paths, Paths::Changed(_)))
        .count();
    let more = gathered.len().saturating_sub(SHOWN);
    gathered.truncate(SHOWN);
    if plans == Plans::Read {
        for in_flight in &mut gathered {
            in_flight.plan = latest_plan(multica, &in_flight.issue);
        }
    }
    Ok(Some(WorkInFlight {
        shown: gathered,
        more,
        unknown,
        keys,
    }))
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
            return "No other issue of this issue's project is unfinished.\n".to_owned();
        }
        let mut text = format!(
            "{} other unfinished issues in this issue's project{}, those overlapping this checkout's changes first, then by priority, then by latest activity:\n",
            self.shown.len() + self.more,
            if self.more > 0 {
                format!("; the first {SHOWN} are shown")
            } else {
                String::new()
            }
        );
        for in_flight in &self.shown {
            in_flight.describe(&self.keys, &mut text);
        }
        text
    }
}

impl InFlight {
    fn describe(&self, keys: &BTreeMap<IssueId, IssueKey>, text: &mut String) {
        let issue = &self.issue;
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
        self.describe_plan(text);
    }

    fn describe_paths(&self, text: &mut String) {
        match &self.paths {
            Paths::Changed(changed) if changed.is_empty() => {
                text.push_str("  Its branch changes nothing yet.\n");
            }
            Paths::Changed(changed) => {
                let shown: Vec<String> = changed
                    .iter()
                    .take(PATHS_SHOWN)
                    .map(|path| format!("`{path}`"))
                    .collect();
                let _ = writeln!(
                    text,
                    "  Its branch changed {} paths: {}{}",
                    changed.len(),
                    shown.join(", "),
                    if changed.len() > PATHS_SHOWN {
                        ", …"
                    } else {
                        ""
                    }
                );
            }
            Paths::NotPushed => {
                text.push_str("  Its branch is not pushed, so what it changes is not known.\n");
            }
            Paths::Unknown(error) => {
                let _ = writeln!(text, "  What its branch changed is not known: {error}");
            }
        }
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
    }

    fn describe_plan(&self, text: &mut String) {
        let issue = &self.issue;
        match &self.plan {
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
                        "    … (the first {PLAN_SHOWN} characters; the whole plan is on {})",
                        issue.key
                    );
                }
            }
        }
    }
}
