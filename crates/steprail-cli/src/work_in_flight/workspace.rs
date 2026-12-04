//! The work in flight of a workspace: the unfinished issues of the projects asked for, each with its
//! latest plan revision and whether it is approved, its blockers, and its last run when an agent or
//! a squad has it. Read from Multica alone, so it tells no overlap. Gathered when asked, the most
//! recently active issues first; nothing is kept between gatherings.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::fmt::Write as _;

use jiff::Timestamp;
use steprail_contract::Approver;
use steprail_multica::{
    AgentId, Assignee, Blocker, Issue, IssueId, IssueRun, IssueScope, Multica, MulticaError, Named,
    Project, ProjectId, RunState, SquadId, StatusCatalog, TimelineEntry, UserId,
};

use super::SHOWN;
use crate::approval::{self, Approved, Unapproved};
use crate::plan_revision::{self, NamedRelation};
use crate::pull_request::{self, Review};
use crate::snapshot::Published;

/// How many issues, the most recently active first, a gathering reads the timeline and runs of.
/// Each costs one or two calls of the `multica` CLI.
const READ: usize = 30;

/// Which projects a gathering reads.
#[derive(Debug)]
pub(crate) enum Scope {
    /// Every project the signed-in identity can see, and the issues in no project.
    Workspace,
    /// The projects named, whether or not they hold an unfinished issue.
    Projects(Vec<Project>),
}

impl Scope {
    /// The projects `names` names, each by id or a prefix of one as `multica project list` shows
    /// it, or the whole workspace when it names none.
    pub(crate) fn named(multica: &Multica, names: &[String]) -> Result<Self, MulticaError> {
        if names.is_empty() {
            return Ok(Self::Workspace);
        }
        let mut projects: Vec<Project> = Vec::new();
        for name in names {
            let project = multica.project(name)?;
            if !projects.iter().any(|named| named.id == project.id) {
                projects.push(project);
            }
        }
        Ok(Self::Projects(projects))
    }
}

/// The work in flight of a workspace at one moment, as far as the identity that gathered it can
/// see.
#[derive(Debug)]
pub(crate) struct WorkspaceWork {
    /// When it was gathered.
    pub(crate) at: Timestamp,
    pub(crate) scope: Scope,
    /// The unfinished issues, by project.
    pub(crate) groups: Vec<Group>,
    /// How many issues were past the reading limit, so their plans and runs are not known.
    pub(crate) unread: usize,
}

/// The unfinished issues of one project, or of none.
#[derive(Debug)]
pub(crate) struct Group {
    pub(crate) grouping: Grouping,
    /// The most recently active first.
    pub(crate) issues: Vec<Tracked>,
}

#[derive(Debug)]
pub(crate) enum Grouping {
    Project(Project),
    /// A project the issues name that the project list does not hold, such as an archived one.
    Unlisted(ProjectId),
    NoProject,
}

/// One unfinished issue.
#[derive(Debug)]
pub(crate) struct Tracked {
    pub(crate) issue: Issue,
    /// Who has it, by the name Multica shows, or by id when Multica lists no name.
    pub(crate) assignee: Option<String>,
    pub(crate) detail: Detail,
}

#[derive(Debug)]
pub(crate) enum Detail {
    /// Past the reading limit.
    Unread,
    Read {
        revision: LatestRevision,
        /// The review its timeline records, or `None` when the timeline could not be read.
        review: Option<Review>,
        runs: Runs,
    },
}

#[derive(Debug)]
pub(crate) enum LatestRevision {
    None,
    Unreadable(String),
    Posted {
        number: u32,
        approval: ApprovalState,
        /// The other issues it names.
        related: Vec<NamedRelation>,
    },
}

#[derive(Debug)]
pub(crate) enum ApprovalState {
    /// The repository contract wanted no approval when the revision was posted.
    NotNeeded,
    Approved(Approved),
    Unapproved(Unapproved),
}

#[derive(Debug)]
pub(crate) enum Runs {
    /// A member has the issue, or nobody does, so its runs are not read.
    NotRead,
    Unreadable(String),
    Read {
        /// Whether a run of it is queued or going.
        running: bool,
        latest: Option<Box<IssueRun>>,
    },
}

/// The unfinished issues within `scope`, the most recently active read in full.
pub(crate) fn gather(multica: &Multica, scope: Scope) -> Result<WorkspaceWork, MulticaError> {
    let at = Timestamp::now();
    let catalog = multica.status_catalog()?;
    let unfinished = catalog.unfinished();
    let (projects, mut issues) = match &scope {
        Scope::Workspace => (
            multica.projects()?,
            multica.issues(IssueScope::Workspace, &unfinished)?,
        ),
        Scope::Projects(projects) => {
            let mut issues = Vec::new();
            for project in projects {
                issues.extend(multica.issues(IssueScope::Project(&project.id), &unfinished)?);
            }
            (projects.clone(), issues)
        }
    };
    let names = Names::read(multica)?;
    issues.sort_by_key(|issue| Reverse(issue.last_activity_at));
    let unread = issues.len().saturating_sub(READ);
    let tracked = issues
        .into_iter()
        .enumerate()
        .map(|(index, issue)| Tracked {
            assignee: names.assignee(&issue),
            detail: if index < READ {
                let (revision, review) = from_timeline(multica, &issue, &catalog);
                Detail::Read {
                    revision,
                    review,
                    runs: runs(multica, &issue),
                }
            } else {
                Detail::Unread
            },
            issue,
        })
        .collect();
    Ok(WorkspaceWork {
        at,
        scope,
        groups: group(tracked, projects),
        unread,
    })
}

/// What the issue's timeline says: its latest plan revision and its review.
fn from_timeline(
    multica: &Multica,
    issue: &Issue,
    catalog: &StatusCatalog,
) -> (LatestRevision, Option<Review>) {
    match multica.timeline(&issue.id) {
        Ok(timeline) => (
            latest_revision(&timeline, issue, catalog),
            Some(pull_request::review(&timeline)),
        ),
        Err(error) => (LatestRevision::Unreadable(error.to_string()), None),
    }
}

/// The issue's latest plan revision, judged as the step tools judge it before committing a step,
/// short of the rules only the session that commits can apply: that its own identity did not make
/// the approving move, and that the repository's requirement sources, which only its checkout can
/// read, did not change since.
fn latest_revision(
    timeline: &[TimelineEntry],
    issue: &Issue,
    catalog: &StatusCatalog,
) -> LatestRevision {
    let revisions = match plan_revision::revisions(timeline) {
        Ok(revisions) => revisions,
        Err(error) => return LatestRevision::Unreadable(error.to_string()),
    };
    let Some(latest) = revisions.last() else {
        return LatestRevision::None;
    };
    let approval = match latest.approver {
        None => ApprovalState::NotNeeded,
        Some(Approver::AnotherMember) => {
            match approval::judge(timeline, &revisions, issue, catalog, None, None) {
                Ok(approved) => ApprovalState::Approved(approved),
                Err(unapproved) => ApprovalState::Unapproved(unapproved),
            }
        }
    };
    LatestRevision::Posted {
        number: latest.number,
        approval,
        related: latest.related.clone(),
    }
}

fn runs(multica: &Multica, issue: &Issue) -> Runs {
    if !matches!(
        issue.assignee,
        Some(Assignee::Agent(_) | Assignee::Squad(_))
    ) {
        return Runs::NotRead;
    }
    match multica.issue_runs(&issue.id) {
        Ok(runs) => Runs::Read {
            running: runs
                .iter()
                .any(|run| matches!(run.state, RunState::InFlight(_))),
            latest: runs.into_iter().next().map(Box::new),
        },
        Err(error) => Runs::Unreadable(error.to_string()),
    }
}

/// The issues by project: projects by title, then those the list does not hold, then the issues in
/// no project.
fn group(tracked: Vec<Tracked>, projects: Vec<Project>) -> Vec<Group> {
    let mut projects: BTreeMap<ProjectId, Project> = projects
        .into_iter()
        .map(|project| (project.id.clone(), project))
        .collect();
    let mut by_project: BTreeMap<Option<ProjectId>, Vec<Tracked>> = BTreeMap::new();
    for tracked in tracked {
        by_project
            .entry(tracked.issue.project.clone())
            .or_default()
            .push(tracked);
    }
    let mut groups: Vec<Group> = by_project
        .into_iter()
        .map(|(project, issues)| Group {
            grouping: match project {
                None => Grouping::NoProject,
                Some(id) => projects
                    .remove(&id)
                    .map_or(Grouping::Unlisted(id), Grouping::Project),
            },
            issues,
        })
        .collect();
    groups.sort_by(|left, right| left.grouping.order().cmp(&right.grouping.order()));
    groups
}

impl Grouping {
    fn order(&self) -> (u8, &str) {
        match self {
            Self::Project(project) => (0, &project.title),
            Self::Unlisted(id) => (1, id.as_ref()),
            Self::NoProject => (2, ""),
        }
    }

    fn describe(&self) -> String {
        match self {
            Self::Project(project) => format!("project {}", project.title),
            Self::Unlisted(id) => format!("project {id}, which the project list does not hold"),
            Self::NoProject => "no project".to_owned(),
        }
    }
}

/// The names Multica shows for the members, agents and squads issues are assigned to.
struct Names {
    members: BTreeMap<UserId, String>,
    agents: BTreeMap<AgentId, String>,
    squads: BTreeMap<SquadId, String>,
}

impl Names {
    fn read(multica: &Multica) -> Result<Self, MulticaError> {
        fn by_id<Id: Ord>(named: Vec<Named<Id>>) -> BTreeMap<Id, String> {
            named
                .into_iter()
                .map(|named| (named.id, named.name))
                .collect()
        }
        Ok(Self {
            members: by_id(multica.members()?),
            agents: by_id(multica.agents()?),
            squads: by_id(multica.squads()?),
        })
    }

    fn assignee(&self, issue: &Issue) -> Option<String> {
        fn named<Id: Ord + ToString>(names: &BTreeMap<Id, String>, id: &Id) -> String {
            names.get(id).cloned().unwrap_or_else(|| id.to_string())
        }
        issue.assignee.as_ref().map(|assignee| match assignee {
            Assignee::Member(id) => named(&self.members, id),
            Assignee::Agent(id) => named(&self.agents, id),
            Assignee::Squad(id) => named(&self.squads, id),
            Assignee::Other(kind) => kind.clone(),
        })
    }
}

impl WorkspaceWork {
    /// Every unfinished issue, with its group.
    pub(crate) fn issues(&self) -> impl Iterator<Item = (&Group, &Tracked)> {
        self.groups
            .iter()
            .flat_map(|group| group.issues.iter().map(move |tracked| (group, tracked)))
    }

    /// The issues whose latest plan revision needs an approval it does not have, with its number
    /// and why.
    pub(crate) fn unapproved(&self) -> Vec<Listed<'_, (u32, &Unapproved)>> {
        self.listed(Tracked::unapproved)
    }

    /// The issues an agent or a squad has, with no run going and the last one, which failed or was
    /// cancelled.
    pub(crate) fn stopped(&self) -> Vec<Listed<'_, &IssueRun>> {
        self.listed(Tracked::stopped_run)
    }

    /// How many of the issues read in full have a timeline or runs Multica did not give, so their
    /// plans or runs are not known.
    pub(crate) fn unreadable(&self) -> usize {
        self.issues()
            .filter(|(_, tracked)| tracked.unreadable())
            .count()
    }

    /// Whether `issue` is one of the unfinished issues gathered.
    pub(crate) fn holds(&self, issue: &IssueId) -> bool {
        self.issues().any(|(_, tracked)| tracked.issue.id == *issue)
    }

    /// The issues that wait on an unfinished issue, with the issues they wait on.
    pub(crate) fn blocked(&self) -> Vec<Listed<'_, Vec<&Blocker>>> {
        self.listed(|tracked| {
            let waits: Vec<&Blocker> = tracked.waits_on().collect();
            (!waits.is_empty()).then_some(waits)
        })
    }

    fn listed<'a, T>(&'a self, fact: impl Fn(&'a Tracked) -> Option<T>) -> Vec<Listed<'a, T>> {
        self.issues()
            .filter_map(|(group, tracked)| {
                fact(tracked).map(|fact| Listed {
                    group,
                    tracked,
                    fact,
                })
            })
            .collect()
    }

    /// The work in flight as the agent reads it, for the person in its session.
    pub(crate) fn describe(&self) -> String {
        let unapproved = self.unapproved();
        let stopped = self.stopped();
        let blocked = self.blocked();
        let scope = match &self.scope {
            Scope::Workspace => "every project this session's Multica identity can see".to_owned(),
            Scope::Projects(projects) => {
                let titles: Vec<&str> = projects
                    .iter()
                    .map(|project| project.title.as_str())
                    .collect();
                format!("the projects {}", titles.join(", "))
            }
        };
        let mut text = format!(
            "The work in flight of {scope} at {}: {} unfinished issues; {} plans not approved, {} issues whose last run failed or was cancelled, {} issues waiting on unfinished ones.\n",
            self.at,
            self.issues().count(),
            unapproved.len(),
            stopped.len(),
            blocked.len(),
        );
        if self.unread > 0 {
            let _ = writeln!(
                text,
                "The plans and runs of the {} least recently active issues were not read.",
                self.unread
            );
        }
        let unreadable = self.unreadable();
        if unreadable > 0 {
            let _ = writeln!(
                text,
                "The plans or runs of {unreadable} issues could not be read; each says why."
            );
        }
        list(
            &mut text,
            "Plans not approved",
            &unapproved,
            |text, (number, reason)| {
                let _ = write!(text, "revision {number}: {reason}");
            },
        );
        list(&mut text, "Runs that stopped", &stopped, |text, run| {
            describe_run(text, run);
        });
        list(
            &mut text,
            "Waiting on unfinished issues",
            &blocked,
            |text, waits| {
                let waits: Vec<String> = waits
                    .iter()
                    .map(|blocker| describe_blocker(blocker))
                    .collect();
                let _ = write!(text, "waits on {}", waits.join(", "));
            },
        );
        for group in &self.groups {
            let _ = writeln!(text, "\n{}:", group.grouping.describe());
            for tracked in group.issues.iter().take(SHOWN) {
                let _ = write!(text, "- ");
                tracked.describe(&mut text);
                text.push('\n');
                super::describe_published(&Published::of(&tracked.issue, self.at), &mut text);
            }
            if group.issues.len() > SHOWN {
                let _ = writeln!(text, "- and {} more", group.issues.len() - SHOWN);
            }
        }
        text
    }
}

/// An unfinished issue, with what a list holds it for.
#[derive(Debug)]
pub(crate) struct Listed<'a, T> {
    pub(crate) group: &'a Group,
    pub(crate) tracked: &'a Tracked,
    pub(crate) fact: T,
}

/// A titled list of `entries`, each naming its issue and project before what `say` says of its
/// fact.
fn list<T>(
    text: &mut String,
    title: &str,
    entries: &[Listed<'_, T>],
    say: impl Fn(&mut String, &T),
) {
    if entries.is_empty() {
        return;
    }
    let _ = writeln!(text, "\n{title}:");
    for entry in entries.iter().take(SHOWN) {
        let _ = write!(
            text,
            "- {} \"{}\" ({}): ",
            entry.tracked.issue.key,
            entry.tracked.issue.title,
            entry.group.grouping.describe()
        );
        say(text, &entry.fact);
        text.push('\n');
    }
    if entries.len() > SHOWN {
        let _ = writeln!(text, "- and {} more", entries.len() - SHOWN);
    }
}

fn describe_run(text: &mut String, run: &IssueRun) {
    let state = match &run.state {
        RunState::InFlight(status) => status.as_str(),
        RunState::Completed => "completed",
        RunState::Failed => "failed",
        RunState::Cancelled => "cancelled",
    };
    let _ = write!(text, "last run {state}, queued at {}", run.created_at);
    if let Some(completed) = run.completed_at {
        let _ = write!(text, ", ended at {completed}");
    }
    if let Some(failure) = &run.failure {
        let _ = write!(text, ": {failure}");
    }
}

fn describe_blocker(blocker: &Blocker) -> String {
    format!(
        "{} \"{}\"{}",
        blocker.key,
        blocker.title,
        if blocker.by_stage {
            " (an earlier stage)"
        } else {
            ""
        }
    )
}

impl Tracked {
    /// The latest plan revision's number and why it is not approved, when it needs approval.
    fn unapproved(&self) -> Option<(u32, &Unapproved)> {
        match &self.detail {
            Detail::Read {
                revision:
                    LatestRevision::Posted {
                        number,
                        approval: ApprovalState::Unapproved(reason),
                        ..
                    },
                ..
            } => Some((*number, reason)),
            _ => None,
        }
    }

    /// The last run, when no run is going and it failed or was cancelled.
    fn stopped_run(&self) -> Option<&IssueRun> {
        match &self.detail {
            Detail::Read {
                runs:
                    Runs::Read {
                        running: false,
                        latest: Some(run),
                    },
                ..
            } if matches!(run.state, RunState::Failed | RunState::Cancelled) => Some(run.as_ref()),
            _ => None,
        }
    }

    /// Whether its timeline or its runs could not be read.
    fn unreadable(&self) -> bool {
        matches!(
            &self.detail,
            Detail::Read {
                revision: LatestRevision::Unreadable(_),
                ..
            } | Detail::Read {
                runs: Runs::Unreadable(_),
                ..
            }
        )
    }

    /// The unfinished issues it waits on.
    fn waits_on(&self) -> impl Iterator<Item = &Blocker> {
        self.issue.blockers.iter().filter(|blocker| !blocker.closed)
    }

    fn describe(&self, text: &mut String) {
        let issue = &self.issue;
        let _ = write!(
            text,
            "{} \"{}\": `{}`, assigned to {}",
            issue.key,
            issue.title,
            issue.status,
            self.assignee.as_deref().unwrap_or("nobody")
        );
        if let Some(active) = issue.last_activity_at {
            let _ = write!(text, ", last active at {active}");
        }
        text.push('.');
        match &self.detail {
            Detail::Unread => text.push_str(" Its plan and runs were not read."),
            Detail::Read {
                revision,
                review,
                runs,
            } => {
                match revision {
                    LatestRevision::None => text.push_str(" No plan revision."),
                    LatestRevision::Unreadable(error) => {
                        let _ = write!(text, " Its plan revisions cannot be read: {error}.");
                    }
                    LatestRevision::Posted {
                        number,
                        approval,
                        related,
                    } => {
                        let _ = write!(text, " Plan revision {number}");
                        match approval {
                            ApprovalState::NotNeeded => text.push_str(", which needs no approval."),
                            ApprovalState::Approved(approved) => {
                                let _ = write!(
                                    text,
                                    ", approved by {} at {}.",
                                    approved.by(),
                                    approved.at
                                );
                            }
                            ApprovalState::Unapproved(_) => text.push_str(", not approved."),
                        }
                        if !related.is_empty() {
                            let named: Vec<String> = related
                                .iter()
                                .map(|named| format!("{} ({})", named.key, named.relation.name()))
                                .collect();
                            let _ = write!(text, " It names {}.", named.join(", "));
                        }
                    }
                }
                match review {
                    None | Some(Review::NotRequested) => {}
                    Some(Review::Requested(url)) => {
                        let _ = write!(text, " Review requested in {url}.");
                    }
                    Some(Review::Unknown) => text.push_str(
                        " Its review was reported in a form this Steprail does not read.",
                    ),
                }
                match runs {
                    Runs::NotRead => {}
                    Runs::Unreadable(error) => {
                        let _ = write!(text, " Its runs cannot be read: {error}.");
                    }
                    Runs::Read { running: true, .. } => text.push_str(" A run is going."),
                    Runs::Read {
                        running: false,
                        latest: None,
                    } => text.push_str(" No run yet."),
                    Runs::Read {
                        running: false,
                        latest: Some(run),
                    } => {
                        text.push(' ');
                        describe_run(text, run);
                        text.push('.');
                    }
                }
            }
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use serde_json::{Value, json};
    use steprail_multica::{IssueId, IssueKey};

    use super::*;
    use crate::plan_revision::{Draft, NeededApproval, Related, Relation, Requirements};

    /// That the plan's work may conflict with APP-3's.
    pub(in crate::work_in_flight) fn conflicting() -> Related {
        Related {
            issue: IssueId::from("issue-3"),
            key: IssueKey::from("APP-3"),
            relation: Relation::ConflictsWith,
            note: "Both change the form.".to_owned(),
        }
    }

    /// A `multica` that answers from the JSON files beside it and logs each call's first two words
    /// to `calls`: `issues.json` for every issue list, `timeline-<id>.json` and `runs-<id>.json`
    /// for an issue's timeline and runs, `project-<id>.json` for a project, `doc.json` for a doc.
    /// It keeps a doc it is given in `doc.md`, and the arguments of a doc update in `update-args`.
    const FAKE_MULTICA: &str = r#"#!/bin/sh
here=$(dirname "$0")
echo "$1 $2" >> "$here/calls"
case "$1 $2" in
  "project get") cat "$here/project-$3.json" 2>/dev/null || { echo "no project found matching id prefix \"$3\"" >&2; exit 1; } ;;
  "project list") cat "$here/projects.json" ;;
  "issue list") cat "$here/issues.json" ;;
  "issue timeline") cat "$here/timeline-$3.json" 2>/dev/null || printf '[]' ;;
  "issue runs") cat "$here/runs-$3.json" 2>/dev/null || printf '[]' ;;
  "issue-status list") printf '%s' '[{"key": "backlog", "category": "backlog"}, {"key": "todo", "category": "todo"}, {"key": "in_progress", "category": "in_progress"}, {"key": "done", "category": "done"}]' ;;
  "workspace member") printf '%s' '[{"user_id": "kim", "name": "Kim", "role": "owner"}, {"user_id": "lee", "name": "Lee", "role": "member"}]' ;;
  "agent list") printf '%s' '[{"id": "agent-1", "name": "steprail-claude"}]' ;;
  "squad list") printf '[]' ;;
  "user profile") printf '%s' '{"id": "kim", "name": "Kim"}' ;;
  "doc create") cat > "$here/doc.md"; printf '%s' '{"id": "doc-1", "title": "진행 중인 작업", "revision": 1, "content": ""}' ;;
  "doc get") cat "$here/doc.json" ;;
  "doc update") printf '%s\n' "$@" > "$here/update-args"; cat > "$here/doc.md" ;;
  *) echo "unexpected: $*" >&2; exit 1 ;;
esac
"#;

    /// The fake `multica` in `root`, answering for the project `p-app` titled App.
    pub(in crate::work_in_flight) fn fake_multica(root: &Path) -> Multica {
        let program = root.join("multica");
        fs::write(&program, FAKE_MULTICA).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let app = json!({"id": "p-app", "title": "App", "visibility": "workspace"});
        write(root, "projects.json", &json!([app]));
        write(root, "project-p-app.json", &app);
        Multica::new(program)
    }

    pub(in crate::work_in_flight) fn write(root: &Path, name: &str, value: &Value) {
        fs::write(root.join(name), value.to_string()).unwrap();
    }

    /// An issue as `multica issue list` lists it, last active at `minute` past ten.
    pub(in crate::work_in_flight) fn issue(
        number: u32,
        project: Option<&str>,
        status: &str,
        minute: u32,
    ) -> Value {
        json!({
            "id": format!("issue-{number}"), "identifier": format!("APP-{number}"),
            "title": format!("Work {number}"), "description": null, "status": status,
            "project_id": project, "last_activity_at": format!("2026-12-03T10:{minute:02}:00Z"),
        })
    }

    /// A timeline holding plan revision 1, which needs another member's approval and names
    /// `related`, posted by `writer` at 10:00, and the status changes `moves` made after it: who,
    /// from, to.
    pub(in crate::work_in_flight) fn revision_timeline(
        writer: (&str, &str),
        related: &[Related],
        moves: &[(&str, &str, &str)],
    ) -> Value {
        let content = plan_revision::render(
            &Draft {
                key: &IssueKey::from("APP-12"),
                number: 1,
                requirements: &Requirements::of(""),
                sources: None,
                plan: "1. Add it.",
                related,
                approval: Some(NeededApproval {
                    approver: Approver::AnotherMember,
                    note: "승인이 필요합니다.",
                }),
            },
            None,
        );
        let mut entries = vec![json!({
            "type": "comment", "id": "comment-1", "actor_type": writer.0, "actor_id": writer.1,
            "created_at": "2026-12-03T10:00:00Z", "updated_at": "2026-12-03T10:00:00Z",
            "content": content,
        })];
        for (minute, (by, from, to)) in (1..).zip(moves) {
            entries.push(json!({
                "type": "activity", "id": format!("move-{minute}"), "actor_type": "member",
                "actor_id": by, "actor_name": by.to_uppercase(), "action": "status_changed",
                "created_at": format!("2026-12-03T10:{minute:02}:30Z"),
                "details": {"from": from, "to": to},
            }));
        }
        Value::from(entries)
    }

    fn keys<'a, T>(listed: &[Listed<'a, T>]) -> Vec<&'a str> {
        listed
            .iter()
            .map(|entry| entry.tracked.issue.key.as_ref())
            .collect()
    }

    #[test]
    fn a_gathering_judges_each_plan_and_last_run_and_names_what_each_issue_waits_on() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let multica = fake_multica(root);
        let mut waiting = issue(3, Some("p-app"), "todo", 3);
        waiting["blocked_by"] = json!([
            {"id": "issue-1", "identifier": "APP-1", "title": "Work 1", "closed": false, "via": "manual"},
            {"id": "issue-4", "identifier": "APP-4", "title": "Work 4", "closed": false, "via": "stage"},
            {"id": "issue-5", "identifier": "APP-5", "title": "Work 5", "closed": true, "via": "manual"},
        ]);
        let mut parked = issue(1, Some("p-app"), "backlog", 5);
        parked["assignee_type"] = "member".into();
        parked["assignee_id"] = "lee".into();
        let mut stopped = issue(2, Some("p-app"), "todo", 4);
        stopped["assignee_type"] = "agent".into();
        stopped["assignee_id"] = "agent-1".into();
        let mut going = issue(4, None, "in_progress", 2);
        going["assignee_type"] = "agent".into();
        going["assignee_id"] = "agent-1".into();
        write(
            root,
            "issues.json",
            &json!({"issues": [waiting, going, parked, stopped], "has_more": false}),
        );
        write(
            root,
            "timeline-issue-1.json",
            &revision_timeline(("member", "kim"), &[], &[]),
        );
        let mut reviewed = revision_timeline(
            ("agent", "agent-1"),
            &[conflicting()],
            &[("lee", "backlog", "todo")],
        );
        reviewed.as_array_mut().unwrap().push(json!({
            "type": "comment", "id": "comment-2", "actor_type": "agent", "actor_id": "agent-1",
            "created_at": "2026-12-03T10:03:00Z", "updated_at": "2026-12-03T10:03:00Z",
            "content": "리뷰를 요청했습니다: x\n\n```steprail\npull-request version=0 url=https://example.com/app/pull/7 head=abc\n```\n",
        }));
        write(root, "timeline-issue-2.json", &reviewed);
        let run = |status: &str| json!({"agent_id": "agent-1", "status": status, "created_at": "2026-12-03T09:00:00Z", "completed_at": null, "failure_reason": "the agent CLI exited", "error": null});
        write(
            root,
            "runs-issue-2.json",
            &json!([run("failed"), run("completed")]),
        );
        write(
            root,
            "runs-issue-4.json",
            &json!([run("running"), run("failed")]),
        );

        let work = gather(&multica, Scope::Workspace).unwrap();

        let unapproved = work.unapproved();
        assert_eq!(keys(&unapproved), ["APP-1"]);
        assert_eq!(*unapproved[0].fact.1, Unapproved::InBacklog { number: 1 });
        let stopped = work.stopped();
        assert_eq!(keys(&stopped), ["APP-2"]);
        assert_eq!(
            stopped[0].fact.failure.as_deref(),
            Some("the agent CLI exited")
        );
        let blocked = work.blocked();
        assert_eq!(keys(&blocked), ["APP-3"]);
        let waits: Vec<(&str, bool)> = blocked[0]
            .fact
            .iter()
            .map(|blocker| (blocker.key.as_ref(), blocker.by_stage))
            .collect();
        assert_eq!(waits, [("APP-1", false), ("APP-4", true)]);

        let grouped: Vec<(String, Vec<&str>)> = work
            .groups
            .iter()
            .map(|group| {
                (
                    group.grouping.describe(),
                    group
                        .issues
                        .iter()
                        .map(|tracked| tracked.issue.key.as_ref())
                        .collect(),
                )
            })
            .collect();
        assert_eq!(
            grouped,
            [
                ("project App".to_owned(), vec!["APP-1", "APP-2", "APP-3"]),
                ("no project".to_owned(), vec!["APP-4"]),
            ]
        );
        let described = work.describe();
        assert!(
            described.contains("APP-2 \"Work 2\": `todo`, assigned to steprail-claude")
                && described.contains("Plan revision 1, approved by LEE at 2026-12-03T10:01:30Z. It names APP-3 (conflicts_with). Review requested in https://example.com/app/pull/7.")
                && described.contains("APP-1 \"Work 1\": `backlog`, assigned to Lee")
                && described.contains("waits on APP-1 \"Work 1\", APP-4 \"Work 4\" (an earlier stage)")
                && described.contains("APP-4 \"Work 4\": `in_progress`, assigned to steprail-claude, last active at 2026-12-03T10:02:00Z. No plan revision. A run is going."),
            "{described}"
        );
    }

    #[test]
    fn only_the_most_recently_active_issues_have_their_plans_and_runs_read() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let multica = fake_multica(root);
        let issues: Vec<Value> = (0..=READ)
            .map(|number| {
                issue(
                    u32::try_from(number).unwrap() + 1,
                    Some("p-app"),
                    "todo",
                    u32::try_from(number).unwrap(),
                )
            })
            .collect();
        write(
            root,
            "issues.json",
            &json!({"issues": issues, "has_more": false}),
        );

        let work = gather(&multica, Scope::Workspace).unwrap();

        assert_eq!(work.unread, 1);
        let least_recent = work.issues().last().unwrap().1;
        assert_eq!(least_recent.issue.key.as_ref(), "APP-1");
        assert!(matches!(least_recent.detail, Detail::Unread));
        let calls = fs::read_to_string(root.join("calls")).unwrap();
        assert_eq!(
            calls
                .lines()
                .filter(|call| *call == "issue timeline")
                .count(),
            READ
        );
    }
}
