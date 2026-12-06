use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::time::Duration;

use serde::Deserialize;
use steprail_process::{Captured, output_within};

use crate::ids::{
    ActivityId, AgentId, CommentId, DocId, IssueId, IssueKey, IssueNumber, ProjectId, RunId,
    SquadId, StatusKey, UserId, WorkflowId,
};
use crate::repository::RepositoryIdentity;
use crate::run::RunContext;

/// The `multica` CLI, signed in as its environment says. In a run it reads the run token, the
/// workspace and the server the daemon gave the run, so what it writes is recorded as the run's
/// agent; in a local session it uses the person's own sign-in.
#[derive(Debug, Clone)]
pub struct Multica {
    program: PathBuf,
}

/// The issue a run works on, and the comment that started it, if one did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunIssue {
    /// The issue.
    pub issue: IssueId,
    /// The comment that started the run. A reply of the run goes under it, since Multica refuses
    /// a top-level comment from a run a comment started.
    pub trigger_comment: Option<CommentId>,
}

/// One of an agent's runs, as `multica agent tasks` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRun {
    /// Its id.
    pub id: RunId,
    /// The issue it works on, or `None` for a run with no issue, such as a chat.
    pub issue: Option<IssueId>,
    /// Where it is.
    pub state: RunState,
}

/// Where a run is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunState {
    /// Waiting or going, by Multica's name for it, such as `queued` or `running`.
    InFlight(String),
    /// Finished, as its agent CLI reported it.
    Completed,
    /// Finished with an error.
    Failed,
    /// Stopped before it finished.
    Cancelled,
}

/// An issue to create.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewIssue<'a> {
    /// Its title.
    pub title: &'a str,
    /// Its description, in Markdown, or empty for none.
    pub description: &'a str,
    /// Its project: an id, or a prefix of one, as `multica issue create --project` takes it.
    pub project: &'a str,
    /// The issue it is a sub-issue of, if any.
    pub parent: Option<&'a IssueId>,
    /// Whom it is assigned to, if anyone.
    pub assignee: Option<NewAssignee<'a>>,
    /// The status it starts in, or Multica's default when `None`.
    pub status: Option<&'a StatusKey>,
    /// What its status does when its linked pull requests merge, or Multica's default when `None`.
    pub on_pull_request_merge: Option<OnMerge>,
}

/// What an issue's status does when the pull requests linked to it merge.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnMerge {
    /// Multica moves it (`--pr-auto-complete on`).
    MoveStatus,
    /// It stays where it is until someone moves it (`--pr-auto-complete off`).
    LeaveStatus,
}

impl OnMerge {
    /// As `--pr-auto-complete` takes it.
    fn flag(self) -> &'static str {
        match self {
            Self::MoveStatus => "on",
            Self::LeaveStatus => "off",
        }
    }
}

/// What to change of an issue; `None` leaves that field as it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct IssueUpdate<'a> {
    /// Its new title.
    pub title: Option<&'a str>,
    /// Its new description, in Markdown. It is not empty: the CLI clears no description.
    pub description: Option<&'a str>,
    /// What its status does when its linked pull requests merge.
    pub on_pull_request_merge: Option<OnMerge>,
    /// Whom it is assigned to now.
    pub assignee: Option<NewAssignee<'a>>,
}

/// Whom an issue is assigned to as it is created or changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewAssignee<'a> {
    /// A person, by their user id.
    Member(&'a UserId),
    /// A Multica agent.
    Agent(&'a AgentId),
}

impl<'a> NewAssignee<'a> {
    fn id(self) -> &'a str {
        match self {
            Self::Member(user) => user.as_ref(),
            Self::Agent(agent) => agent.as_ref(),
        }
    }
}

/// Which issues a listing reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueScope<'a> {
    /// The issues of one project.
    Project(&'a ProjectId),
    /// The issues of every project the signed-in identity can see.
    Workspace,
}

/// An issue, as much of it as Steprail reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    /// Its id, which never changes.
    pub id: IssueId,
    /// Its key.
    pub key: IssueKey,
    /// Its number, which its key ends with.
    pub number: IssueNumber,
    /// Its title.
    pub title: String,
    /// Its description, in Markdown. Empty when it has none.
    pub description: String,
    /// The status it is in.
    pub status: StatusKey,
    /// The project it belongs to, if any.
    pub project: Option<ProjectId>,
    /// How urgent it is.
    pub priority: Priority,
    /// Who it is assigned to, if anyone.
    pub assignee: Option<Assignee>,
    /// The issue it is a sub-issue of, if any.
    pub parent: Option<IssueId>,
    /// Its stage among its parent's sub-issues. A later stage waits for every earlier one to finish.
    pub stage: Option<u32>,
    /// The issues it waits on, finished or not.
    pub blockers: Vec<Blocker>,
    /// The issues waiting on it, finished or not, or `None` when Multica did not say: it says only
    /// for an issue read by itself, and not when it could not read them.
    pub dependents: Option<Vec<Dependent>>,
    /// When something last happened on it, when Multica says.
    pub last_activity_at: Option<jiff::Timestamp>,
    /// Its metadata: what tools record on it by key. Changing it leaves nothing on the timeline.
    pub metadata: BTreeMap<String, MetadataValue>,
}

/// A value of an issue's metadata. Multica keeps only these three kinds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MetadataValue {
    /// A string.
    String(String),
    /// A number, as JSON writes it.
    Number(serde_json::Number),
    /// `true` or `false`.
    Bool(bool),
}

/// How urgent an issue is, most urgent first.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    /// `urgent`.
    Urgent,
    /// `high`.
    High,
    /// `medium`.
    Medium,
    /// `low`.
    Low,
    /// `none`: not set.
    None,
    /// A priority this Steprail does not know, by its name.
    Other(String),
}

impl std::fmt::Display for Priority {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Urgent => "urgent",
            Self::High => "high",
            Self::Medium => "medium",
            Self::Low => "low",
            Self::None => "none",
            Self::Other(name) => name,
        })
    }
}

/// Who an issue is assigned to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Assignee {
    /// A person.
    Member(UserId),
    /// A Multica agent.
    Agent(AgentId),
    /// A squad, whose leader agent takes the work.
    Squad(SquadId),
    /// A kind this Steprail does not know, by its name.
    Other(String),
}

/// One who belongs to a squad: its leader agent, or a member agent or person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SquadMember {
    /// A Multica agent.
    Agent(AgentId),
    /// A person.
    Member(UserId),
    /// A kind this Steprail does not know, by its name.
    Other(String),
}

/// An issue another one waits on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Blocker {
    /// Its id.
    pub issue: IssueId,
    /// Its key.
    pub key: IssueKey,
    /// Its title.
    pub title: String,
    /// Whether it is finished or dropped, so it no longer holds the other back.
    pub closed: bool,
    /// Whether it was set by hand (`--blocked-by`) or comes from an earlier stage.
    pub by_stage: bool,
}

/// An issue that waits on another one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Dependent {
    /// Its id.
    pub issue: IssueId,
    /// Its key.
    pub key: IssueKey,
    /// Its title.
    pub title: String,
    /// Whether it is finished or dropped.
    pub closed: bool,
}

/// Who did something Multica records, as its `actor_type` and `actor_id` (or `author_type` and
/// `author_id`) say.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Actor {
    /// A person, with the name Multica shows for them when it gives one.
    Member {
        /// Their user id.
        user: UserId,
        /// Their name.
        name: Option<String>,
    },
    /// A Multica agent, through a run token.
    Agent(AgentId),
    /// Multica itself, such as its pull request automation.
    System,
    /// A kind this Steprail does not know, by its name.
    Other(String),
}

/// A comment on an issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    /// Its id.
    pub id: CommentId,
    /// Who wrote it.
    pub author: Actor,
    /// The comment it replies to, if it is a reply.
    pub parent: Option<CommentId>,
    /// What it says, in Markdown. A deleted comment keeps what Multica leaves of it.
    pub content: String,
    /// When it was written.
    pub created_at: jiff::Timestamp,
    /// When its content last changed, or its thread was last resolved or reopened: `created_at`
    /// until one of those happens. Reactions and attachments leave it as it is.
    pub updated_at: jiff::Timestamp,
    /// Whether it was deleted.
    pub deleted: bool,
    /// Whether its thread is resolved on it: Multica marks at most one comment of a thread, the
    /// root or a reply, as the thread's conclusion, and folds the thread away.
    pub resolved: bool,
    /// The revision Multica holds it at, which an update must name, when the listing says it.
    pub revision: Option<u64>,
}

/// A comment just posted, as `multica issue comment update` needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostedComment {
    /// Its id.
    pub id: CommentId,
    /// The revision Multica holds it at, which an update must name. It rises on reactions and
    /// attachments too, so it does not tell an edit apart.
    revision: u64,
}

/// What an issue's timeline holds that Steprail reads, in Multica's order: oldest first, by when
/// it happened and then by id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimelineEntry {
    /// A comment.
    Comment(Comment),
    /// A change of the issue's status.
    StatusChanged(StatusChange),
}

/// A change of an issue's status, from its timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusChange {
    /// The timeline activity that records it.
    pub id: ActivityId,
    /// Who changed it.
    pub by: Actor,
    /// The status it left.
    pub from: StatusKey,
    /// The status it moved to.
    pub to: StatusKey,
    /// When.
    pub at: jiff::Timestamp,
}

/// The lifecycle category of a status. The built-in statuses fall into the first four, and a
/// custom status is created in one of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusCategory {
    /// Not started: `backlog`, `todo`.
    Unstarted,
    /// Under way: `in_progress`, `in_review`, `blocked`.
    Started,
    /// Finished: `done`.
    Done,
    /// Dropped: `cancelled`.
    Closed,
    /// A category this Steprail does not know, by its name.
    Other(String),
}

/// A workspace's statuses with the category of each, archived ones included, since an issue can
/// still be in one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusCatalog {
    categories: BTreeMap<StatusKey, StatusCategory>,
}

/// A Multica user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct User {
    /// Their id.
    pub id: UserId,
    /// Their name.
    pub name: String,
}

/// One run of an issue, as `multica issue runs` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IssueRun {
    /// The agent that runs it.
    pub agent: AgentId,
    /// Where it is.
    pub state: RunState,
    /// When it was queued.
    pub created_at: jiff::Timestamp,
    /// When it finished, if it has.
    pub completed_at: Option<jiff::Timestamp>,
    /// Why it failed, as Multica classifies it, or else the error it reported.
    pub failure: Option<String>,
}

/// A member, an agent or a squad, by the name Multica shows for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Named<Id> {
    /// Its id.
    pub id: Id,
    /// Its name.
    pub name: String,
}

/// A project, as much of it as Steprail reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    /// Its id.
    pub id: ProjectId,
    /// Its title.
    pub title: String,
    /// Who can see it.
    pub visibility: Visibility,
    /// The workflow of its own it follows, if any: Multica tells its runs' agents to move its issues
    /// as that workflow says rather than by the built-in statuses.
    pub workflow: Option<WorkflowId>,
}

impl Project {
    /// The one project of `projects` that `name` names, as a person or an agent names it: the one
    /// whose id begins with it, as `multica project list` shows an id's first characters, or whose
    /// title is it, letter case aside.
    ///
    /// # Errors
    ///
    /// Returns that no project or several answer to `name`, with the projects to choose from.
    pub fn named(projects: &[Self], name: &str) -> Result<Self, MulticaError> {
        let name = name.trim();
        let wanted = name.to_lowercase();
        let named: Vec<Self> = projects
            .iter()
            .filter(|project| {
                !wanted.is_empty()
                    && (project.id.as_ref().to_lowercase().starts_with(&wanted)
                        || project.title.to_lowercase() == wanted)
            })
            .cloned()
            .collect();
        match named.as_slice() {
            [project] => Ok(project.clone()),
            [] => Err(MulticaError::NoProjectNamed {
                name: name.to_owned(),
                projects: projects.to_vec(),
            }),
            _ => Err(MulticaError::ProjectsNamed {
                name: name.to_owned(),
                projects: named,
            }),
        }
    }
}

impl Named<UserId> {
    /// The one member of `members` that `name` names, as a person names them: the one whose user
    /// id begins with it, or whose name is it, letter case aside.
    ///
    /// # Errors
    ///
    /// Returns that no member or several answer to `name`, with the members to choose from.
    pub fn member(members: &[Self], name: &str) -> Result<Self, MulticaError> {
        let name = name.trim();
        let wanted = name.to_lowercase();
        let named: Vec<Self> = members
            .iter()
            .filter(|member| {
                !wanted.is_empty()
                    && (member.id.as_ref().to_lowercase().starts_with(&wanted)
                        || member.name.to_lowercase() == wanted)
            })
            .cloned()
            .collect();
        match named.as_slice() {
            [member] => Ok(member.clone()),
            [] => Err(MulticaError::NoMemberNamed {
                name: name.to_owned(),
                members: members.to_vec(),
            }),
            _ => Err(MulticaError::MembersNamed {
                name: name.to_owned(),
                members: named,
            }),
        }
    }
}

/// Who can see a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Visibility {
    /// Every member of the workspace.
    Workspace,
    /// Only the members it is shared with.
    Private,
    /// A visibility this Steprail does not know, by its name.
    Other(String),
}

/// A Multica doc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Doc {
    /// Its id.
    pub id: DocId,
    /// Its title.
    pub title: String,
    /// Its revision, which a write names to replace exactly this content.
    pub revision: u64,
    /// Its content, in Markdown.
    pub content: String,
}

/// Whether a status change may start the issue's assigned agent's run, as Multica decides it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStart {
    /// Multica decides, as for any status change.
    Allowed,
    /// No run starts (`--no-start`).
    Suppressed,
}

impl FromIterator<(StatusKey, StatusCategory)> for StatusCatalog {
    fn from_iter<T: IntoIterator<Item = (StatusKey, StatusCategory)>>(statuses: T) -> Self {
        Self {
            categories: statuses.into_iter().collect(),
        }
    }
}

impl StatusCatalog {
    /// The statuses of work that is not finished or dropped: those whose category is unstarted or
    /// started.
    #[must_use]
    pub fn unfinished(&self) -> Vec<StatusKey> {
        self.categories
            .iter()
            .filter(|(_, category)| {
                matches!(
                    category,
                    StatusCategory::Unstarted | StatusCategory::Started
                )
            })
            .map(|(key, _)| key.clone())
            .collect()
    }

    /// Every status of the catalog, whatever its category.
    #[must_use]
    pub fn all(&self) -> Vec<StatusKey> {
        self.categories.keys().cloned().collect()
    }

    /// The category of `key`, or `None` for a status the catalog does not hold.
    #[must_use]
    pub fn category(&self, key: &StatusKey) -> Option<&StatusCategory> {
        self.categories.get(key)
    }

    /// Whether `change` takes the issue out of `backlog` into a status that is neither backlog nor
    /// finished nor dropped: the change Multica starts the issue's assigned agent's run on. A
    /// status the catalog does not hold does not count.
    #[must_use]
    pub fn leaves_backlog_for_work(&self, change: &StatusChange) -> bool {
        change.from.is_backlog()
            && !change.to.is_backlog()
            && matches!(
                self.category(&change.to),
                Some(StatusCategory::Unstarted | StatusCategory::Started)
            )
    }
}

/// Something a project lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectResource {
    /// A git repository (`github_repo`).
    Repository(Repository),
    /// A directory on a person's machine, which runs work in place (`local_directory`).
    LocalDirectory,
    /// A kind this Steprail does not know, by its name.
    Other(String),
}

/// A git repository a project lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    /// Its clone URL.
    pub url: String,
    /// The branch, tag or commit the project checks out instead of the remote's default branch.
    pub pinned_ref: Option<String>,
}

impl Repository {
    /// The repository its URL names, as Multica tells repositories apart.
    #[must_use]
    pub fn identity(&self) -> RepositoryIdentity {
        RepositoryIdentity::of_url(&self.url)
    }
}

/// The most a comment's content holds, in Unicode code points: Multica refuses a longer one.
pub const COMMENT_MAX_CHARS: usize = 65_536;

/// Why a `multica` call gave no answer Steprail can use.
#[derive(Debug, thiserror::Error)]
pub enum MulticaError {
    /// A comment is longer than Multica takes, so it was not sent.
    #[error(
        "the comment is {chars} characters long, more than the {COMMENT_MAX_CHARS} Multica takes"
    )]
    CommentTooLong {
        /// How many Unicode code points it holds.
        chars: usize,
    },
    /// The CLI could not be started.
    #[error("cannot start `{program}`: {cause}")]
    Spawn {
        /// The program.
        program: String,
        /// Why.
        cause: std::io::Error,
    },
    /// The CLI ran and failed.
    #[error("`multica {command}` failed ({status}): {stderr}")]
    Failed {
        /// The subcommand and its arguments.
        command: String,
        /// How it exited.
        status: ExitStatus,
        /// What it wrote to stderr.
        stderr: String,
    },
    /// The CLI ran past its limit and was stopped with everything it started.
    #[error("`multica {command}` ran past {} minutes and was stopped", .limit.as_secs() / 60)]
    TimedOut {
        /// The subcommand and its arguments.
        command: String,
        /// How long it was let run.
        limit: Duration,
    },
    /// The CLI's output is not the shape this Steprail reads.
    #[error("`multica {command}` printed what this Steprail cannot read: {reason}")]
    Output {
        /// The subcommand and its arguments.
        command: String,
        /// What did not fit.
        reason: String,
    },
    /// The run is not among the runs the CLI lists for its agent.
    #[error("run {run} is not among the latest runs `multica agent tasks` lists for its agent")]
    RunNotListed {
        /// The run.
        run: RunId,
    },
    /// No project the signed-in identity can see answers to a name.
    #[error(
        "no project you can see has the title \"{name}\" or an id beginning with it; the projects are {}",
        listed(.projects)
    )]
    NoProjectNamed {
        /// The name.
        name: String,
        /// The projects the signed-in identity can see.
        projects: Vec<Project>,
    },
    /// More than one project answers to a name.
    #[error("\"{name}\" names {}: give more of the id of the one you mean", listed(.projects))]
    ProjectsNamed {
        /// The name.
        name: String,
        /// The projects that answer to it.
        projects: Vec<Project>,
    },
    /// No member of the workspace answers to a name.
    #[error(
        "no member of the workspace has the name \"{name}\" or a user id beginning with it; the members are {}",
        listed_members(.members)
    )]
    NoMemberNamed {
        /// The name.
        name: String,
        /// The workspace's members.
        members: Vec<Named<UserId>>,
    },
    /// More than one member answers to a name.
    #[error(
        "\"{name}\" names {}: give more of the user id of the one you mean",
        listed_members(.members)
    )]
    MembersNamed {
        /// The name.
        name: String,
        /// The members that answer to it.
        members: Vec<Named<UserId>>,
    },
}

/// Whether Multica takes `one` and `other` as the same title when it refuses to create an issue
/// beside an unfinished one of the same project and parent: they are equal once lowercased, with
/// each run of whitespace made one space and none at either end.
fn same_title(one: &str, other: &str) -> bool {
    let compared = |title: &str| {
        title
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    compared(one) == compared(other)
}

/// Refuses `content` when Multica would refuse it as a comment for its length.
fn within_comment_limit(content: &str) -> Result<(), MulticaError> {
    match content.chars().count() {
        chars if chars > COMMENT_MAX_CHARS => Err(MulticaError::CommentTooLong { chars }),
        _ => Ok(()),
    }
}

/// Projects as an agent or a person picks among them: each by its id and title.
fn listed(projects: &[Project]) -> String {
    each_named(
        projects
            .iter()
            .map(|project| (project.id.as_ref(), project.title.as_str())),
    )
}

fn listed_members(members: &[Named<UserId>]) -> String {
    each_named(
        members
            .iter()
            .map(|member| (member.id.as_ref(), member.name.as_str())),
    )
}

/// Each `(id, name)` as `id "name"`, or `none`.
fn each_named<'a>(named: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    let named: Vec<String> = named.map(|(id, name)| format!("{id} \"{name}\"")).collect();
    if named.is_empty() {
        "none".to_owned()
    } else {
        named.join(", ")
    }
}

/// How many of an agent's latest runs one listing asks for, the most the CLI allows. A running run
/// is among them.
const LISTED_RUNS: &str = "200";

/// How many issues one page of `multica issue list` holds, the most the CLI allows.
const LISTED_ISSUES: &str = "100";
/// The `--metadata` argument that lists the issues whose metadata `key` holds the string `value`.
/// The CLI reads the value as JSON, so a string written as one stays a string even when it reads
/// as a number or `true`. The flag is a list, which the CLI reads as CSV, so the pair is one quoted
/// CSV field: the JSON string's quotes, and a comma in the value, stay in it.
fn metadata_filter(key: &str, value: &str) -> String {
    let pair = format!("{key}={}", serde_json::Value::String(value.to_owned()));
    format!("\"{}\"", pair.replace('"', "\"\""))
}

/// How long one `multica` call may run. The CLI stops each HTTP request after 30 seconds unless
/// `MULTICA_HTTP_TIMEOUT` says otherwise, and a call makes a few, so one that runs longer is taken
/// to hang and is stopped rather than holding the step tools.
const LIMIT: Duration = Duration::from_mins(5);
/// The status the CLI exits with when what it was asked for is not found (`ExitNotFound`).
const NOT_FOUND: i32 = 4;
/// How long `multica repo checkout` may run: it clones or fetches the repository, as long as a
/// `git` call the step tools make may.
const CHECKOUT_LIMIT: Duration = Duration::from_mins(30);

fn agent_tasks(agent: &AgentId) -> [&str; 7] {
    [
        "agent",
        "tasks",
        agent.as_ref(),
        "--output",
        "json",
        "--limit",
        LISTED_RUNS,
    ]
}

impl Multica {
    /// `MULTICA_CLI_PATH` when it is set, as the daemon sets it for a run, or else `multica` on the
    /// `PATH`.
    #[must_use]
    pub fn from_env() -> Self {
        let program = std::env::var_os("MULTICA_CLI_PATH")
            .filter(|path| !path.is_empty())
            .map_or_else(|| PathBuf::from("multica"), PathBuf::from);
        Self { program }
    }

    /// The CLI at `program`.
    #[must_use]
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
        }
    }

    /// The issue the run works on, or `None` for a run with no issue, such as a chat.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer, or that it does not list the run.
    pub fn run_issue(&self, run: &RunContext) -> Result<Option<RunIssue>, MulticaError> {
        let args = agent_tasks(&run.agent);
        let stdout = self.call(&args, None, None)?.stdout;
        parse_run_issue(&stdout, &run.run).map_err(|error| error.into_multica(&args))
    }

    /// The latest runs of `agent`, newest first.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn agent_runs(&self, agent: &AgentId) -> Result<Vec<AgentRun>, MulticaError> {
        let args = agent_tasks(agent);
        let stdout = self.call(&args, None, None)?.stdout;
        parse_agent_runs(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// The issue `reference` names: its key, such as `APP-12`, or its id.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn issue(&self, reference: &str) -> Result<Issue, MulticaError> {
        let args = ["issue", "get", reference, "--output", "json"];
        let stdout = self.call(&args, None, None)?.stdout;
        parse_issue(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// The sub-issues of `issue`, staged or not, in every status.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn sub_issues(&self, issue: &IssueId) -> Result<Vec<Issue>, MulticaError> {
        let args = ["issue", "children", issue.as_ref(), "--output", "json"];
        let stdout = self.call(&args, None, None)?.stdout;
        parse_sub_issues(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// Creates `issue`.
    ///
    /// # Errors
    ///
    /// Returns why the CLI did not create it.
    pub fn create_issue(&self, issue: &NewIssue<'_>) -> Result<Issue, MulticaError> {
        let mut args = vec![
            "issue",
            "create",
            "--title",
            issue.title,
            "--project",
            issue.project,
            "--output",
            "json",
        ];
        // The CLI refuses an empty `--description-stdin`; an issue without one has none.
        let description = Some(issue.description).filter(|description| !description.is_empty());
        if description.is_some() {
            args.push("--description-stdin");
        }
        if let Some(parent) = issue.parent {
            args.extend(["--parent", parent.as_ref()]);
        }
        if let Some(assignee) = issue.assignee {
            args.extend(["--assignee-id", assignee.id()]);
        }
        if let Some(status) = issue.status {
            args.extend(["--status", status.as_ref()]);
        }
        if let Some(on_merge) = issue.on_pull_request_merge {
            args.extend(["--pr-auto-complete", on_merge.flag()]);
        }
        let stdout = self.call(&args, None, description)?.stdout;
        parse_issue(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// Changes of `issue` what `update` names, and nothing when it names nothing.
    ///
    /// # Errors
    ///
    /// Returns why the CLI did not change it.
    pub fn update_issue(
        &self,
        issue: &IssueId,
        update: &IssueUpdate<'_>,
    ) -> Result<(), MulticaError> {
        let mut args = vec!["issue", "update", issue.as_ref()];
        if let Some(title) = update.title {
            args.extend(["--title", title]);
        }
        if update.description.is_some() {
            args.push("--description-stdin");
        }
        if let Some(on_merge) = update.on_pull_request_merge {
            args.extend(["--pr-auto-complete", on_merge.flag()]);
        }
        if let Some(assignee) = update.assignee {
            args.extend(["--assignee-id", assignee.id()]);
        }
        if args.len() == 3 {
            return Ok(());
        }
        self.call(&args, None, update.description).map(drop)
    }

    /// The issues within `scope` in one of `statuses`, in Multica's board order. No status lists
    /// nothing.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn issues(
        &self,
        scope: IssueScope<'_>,
        statuses: &[StatusKey],
    ) -> Result<Vec<Issue>, MulticaError> {
        match scope {
            IssueScope::Project(project) => {
                self.list_issues(&["--project", project.as_ref()], statuses)
            }
            IssueScope::Workspace => self.list_issues(&[], statuses),
        }
    }

    /// The issues of `project` in one of `statuses`, directly under `parent` or under no issue,
    /// whose title is `title` as Multica tells titles apart when it refuses to create an issue
    /// beside an unfinished one with the same title ([`same_title`]). Multica also passes over an
    /// issue waiting in triage, which a listing does not tell apart.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn issues_titled(
        &self,
        project: &ProjectId,
        parent: Option<&IssueId>,
        title: &str,
        statuses: &[StatusKey],
    ) -> Result<Vec<Issue>, MulticaError> {
        Ok(self
            .issues(IssueScope::Project(project), statuses)?
            .into_iter()
            .filter(|issue| issue.parent.as_ref() == parent && same_title(&issue.title, title))
            .collect())
    }

    /// The issues of the workspace in one of `statuses` whose metadata `key` holds the string
    /// `value`, filtered by the server. No status lists nothing.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn issues_with_metadata(
        &self,
        key: &str,
        value: &str,
        statuses: &[StatusKey],
    ) -> Result<Vec<Issue>, MulticaError> {
        let filter = metadata_filter(key, value);
        self.list_issues(&["--metadata", filter.as_str()], statuses)
    }

    /// The issues `issue list` lists with `filters` in one of `statuses`, page by page.
    fn list_issues(
        &self,
        filters: &[&str],
        statuses: &[StatusKey],
    ) -> Result<Vec<Issue>, MulticaError> {
        if statuses.is_empty() {
            return Ok(Vec::new());
        }
        let statuses: Vec<&str> = statuses.iter().map(AsRef::as_ref).collect();
        let statuses = statuses.join(",");
        let mut issues = Vec::new();
        loop {
            let offset = issues.len().to_string();
            let mut args = vec!["issue", "list"];
            args.extend(filters);
            args.extend([
                "--status",
                statuses.as_str(),
                "--output",
                "json",
                "--limit",
                LISTED_ISSUES,
                "--offset",
                offset.as_str(),
            ]);
            let stdout = self.call(&args, None, None)?.stdout;
            let (page, more) =
                parse_issue_page(&stdout).map_err(|error| error.into_multica(&args))?;
            let read = page.len();
            issues.extend(page);
            if !more || read == 0 {
                return Ok(issues);
            }
        }
    }

    /// Records the string `value` under `key` in `issue`'s metadata.
    ///
    /// # Errors
    ///
    /// Returns why the CLI did not, such as a key Multica refuses or a metadata already full.
    pub fn set_metadata(
        &self,
        issue: &IssueId,
        key: &str,
        value: &str,
    ) -> Result<(), MulticaError> {
        let args = [
            "issue",
            "metadata",
            "set",
            issue.as_ref(),
            "--key",
            key,
            "--value",
            value,
            "--type",
            "string",
            "--output",
            "json",
        ];
        self.call(&args, None, None).map(drop)
    }

    /// Removes `key` from `issue`'s metadata; a key it does not hold is already gone.
    ///
    /// # Errors
    ///
    /// Returns why the CLI did not.
    pub fn delete_metadata(&self, issue: &IssueId, key: &str) -> Result<(), MulticaError> {
        let args = [
            "issue",
            "metadata",
            "delete",
            issue.as_ref(),
            "--key",
            key,
            "--output",
            "json",
        ];
        self.call(&args, None, None).map(drop)
    }

    /// Makes `issue` wait on `blocker`, by its key: Multica starts no run of `issue` until
    /// `blocker` is finished or dropped.
    ///
    /// # Errors
    ///
    /// Returns why the CLI did not, such as a wait that would make a cycle.
    pub fn add_blocker(&self, issue: &IssueId, blocker: &IssueKey) -> Result<(), MulticaError> {
        let args = [
            "issue",
            "update",
            issue.as_ref(),
            "--blocked-by",
            blocker.as_ref(),
        ];
        self.call(&args, None, None).map(drop)
    }

    /// The comments of the `threads` most recently active threads on `issue`, each thread whole
    /// except that Multica folds a resolved one to its first and last comments.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn recent_comments(
        &self,
        issue: &IssueId,
        threads: NonZeroU32,
    ) -> Result<Vec<Comment>, MulticaError> {
        let threads = threads.to_string();
        let args = [
            "issue",
            "comment",
            "list",
            issue.as_ref(),
            "--output",
            "json",
            "--recent",
            threads.as_str(),
        ];
        let stdout = self.call(&args, None, None)?.stdout;
        parse_comments(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// The comments on `issue` written after `since`, replies included, oldest first, at most 2000.
    /// Multica gives when each was written to the second, and counts one written later within the
    /// second `since` names as after it.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn comments_since(
        &self,
        issue: &IssueId,
        since: jiff::Timestamp,
    ) -> Result<Vec<Comment>, MulticaError> {
        let since = since.to_string();
        let args = [
            "issue",
            "comment",
            "list",
            issue.as_ref(),
            "--since",
            since.as_str(),
            "--output",
            "json",
        ];
        let stdout = self.call(&args, None, None)?.stdout;
        parse_comments(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// The thread on `issue` that `comment` is in: its first comment and every reply, unfolded, or
    /// `None` when Multica has no such comment there, as when it was deleted. The CLI exits with 4
    /// for what is not found, as it tells scripts to branch on.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn thread(
        &self,
        issue: &IssueId,
        comment: &CommentId,
    ) -> Result<Option<Vec<Comment>>, MulticaError> {
        let args = [
            "issue",
            "comment",
            "list",
            issue.as_ref(),
            "--thread",
            comment.as_ref(),
            "--full",
            "--output",
            "json",
        ];
        match self.call(&args, None, None) {
            Ok(answer) => parse_comments(&answer.stdout)
                .map(Some)
                .map_err(|error| error.into_multica(&args)),
            Err(MulticaError::Failed { status, .. }) if status.code() == Some(NOT_FOUND) => {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    /// What `issue`'s timeline holds that Steprail reads: its comments and its status changes. A
    /// timeline holds at most the latest 2000 comments and the latest 2000 activities.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn timeline(&self, issue: &IssueId) -> Result<Vec<TimelineEntry>, MulticaError> {
        let args = ["issue", "timeline", issue.as_ref(), "--output", "json"];
        let stdout = self.call(&args, None, None)?.stdout;
        parse_timeline(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// The workspace's statuses and their categories.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn status_catalog(&self) -> Result<StatusCatalog, MulticaError> {
        let args = [
            "issue-status",
            "list",
            "--include-archived",
            "--output",
            "json",
        ];
        let stdout = self.call(&args, None, None)?.stdout;
        parse_status_catalog(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// The user the CLI is signed in as. With a run token Multica answers with the runtime's
    /// owner, not the run's agent, so it says nothing about who a run writes as.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn signed_in_user(&self) -> Result<User, MulticaError> {
        let args = ["user", "profile", "get", "--output", "json"];
        let stdout = self.call(&args, None, None)?.stdout;
        parse_user(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// Every run of `issue`, newest first.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn issue_runs(&self, issue: &IssueId) -> Result<Vec<IssueRun>, MulticaError> {
        let args = ["issue", "runs", issue.as_ref(), "--output", "json"];
        let stdout = self.call(&args, None, None)?.stdout;
        parse_issue_runs(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// The workspace's members, guests included.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn members(&self) -> Result<Vec<Named<UserId>>, MulticaError> {
        let args = ["workspace", "member", "list", "--output", "json"];
        let stdout = self.call(&args, None, None)?.stdout;
        parse_members(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// The workspace's agents that are not archived.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn agents(&self) -> Result<Vec<Named<AgentId>>, MulticaError> {
        let args = ["agent", "list", "--output", "json"];
        let stdout = self.call(&args, None, None)?.stdout;
        parse_named(&stdout, AgentId).map_err(|error| error.into_multica(&args))
    }

    /// The workspace's squads that are not archived.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn squads(&self) -> Result<Vec<Named<SquadId>>, MulticaError> {
        let args = ["squad", "list", "--output", "json"];
        let stdout = self.call(&args, None, None)?.stdout;
        parse_named(&stdout, SquadId).map_err(|error| error.into_multica(&args))
    }

    /// Who belongs to `squad`: its leader, then its members as Multica lists them.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn squad_members(&self, squad: &SquadId) -> Result<Vec<SquadMember>, MulticaError> {
        let get = ["squad", "get", squad.as_ref(), "--output", "json"];
        let leader = parse_squad_leader(&self.call(&get, None, None)?.stdout)
            .map_err(|error| error.into_multica(&get))?;
        let list = [
            "squad",
            "member",
            "list",
            squad.as_ref(),
            "--output",
            "json",
        ];
        let members = parse_squad_members(&self.call(&list, None, None)?.stdout)
            .map_err(|error| error.into_multica(&list))?;
        Ok(std::iter::once(SquadMember::Agent(leader))
            .chain(members)
            .collect())
    }

    /// The workspace's projects that are not archived, as far as the signed-in identity can see.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn projects(&self) -> Result<Vec<Project>, MulticaError> {
        let args = ["project", "list", "--output", "json"];
        let stdout = self.call(&args, None, None)?.stdout;
        parse_projects(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// The project `name` names among those [`Multica::projects`] lists, as [`Project::named`]
    /// reads a name.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer, or that no project or several answer to `name`.
    pub fn project(&self, name: &str) -> Result<Project, MulticaError> {
        Project::named(&self.projects()?, name)
    }

    /// The member `name` names among those [`Multica::members`] lists, as [`Named::member`] reads
    /// a name.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer, or that no member or several answer to `name`.
    pub fn member(&self, name: &str) -> Result<Named<UserId>, MulticaError> {
        Named::member(&self.members()?, name)
    }

    /// The doc `id` names.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn doc(&self, id: &DocId) -> Result<Doc, MulticaError> {
        let args = ["doc", "get", id.as_ref(), "--output", "json"];
        let stdout = self.call(&args, None, None)?.stdout;
        parse_doc(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// Creates a doc titled `title` holding `content`.
    ///
    /// # Errors
    ///
    /// Returns why the CLI did not create it.
    pub fn create_doc(&self, title: &str, content: &str) -> Result<Doc, MulticaError> {
        let args = [
            "doc",
            "create",
            "--title",
            title,
            "--content-stdin",
            "--output",
            "json",
        ];
        let stdout = self.call(&args, None, Some(content))?.stdout;
        parse_doc(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// Replaces the content of the doc `id` names, as long as it is still at `revision`.
    ///
    /// # Errors
    ///
    /// Returns why the CLI did not, such as a write made since `revision`.
    pub fn update_doc(&self, id: &DocId, revision: u64, content: &str) -> Result<(), MulticaError> {
        let revision = revision.to_string();
        let args = [
            "doc",
            "update",
            id.as_ref(),
            "--base-revision",
            revision.as_str(),
            "--content-stdin",
            "--output",
            "json",
        ];
        self.call(&args, None, Some(content)).map(drop)
    }

    /// Moves `issue` to `status`.
    ///
    /// # Errors
    ///
    /// Returns why the CLI did not move it.
    pub fn set_status(
        &self,
        issue: &IssueId,
        status: &StatusKey,
        run_start: RunStart,
    ) -> Result<(), MulticaError> {
        let mut args = vec!["issue", "status", issue.as_ref(), status.as_ref()];
        if run_start == RunStart::Suppressed {
            args.push("--no-start");
        }
        self.call(&args, None, None).map(drop)
    }

    /// What a project lists, in its order.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn project_resources(
        &self,
        project: &ProjectId,
    ) -> Result<Vec<ProjectResource>, MulticaError> {
        let args = [
            "project",
            "resource",
            "list",
            project.as_ref(),
            "--output",
            "json",
        ];
        let stdout = self.call(&args, None, None)?.stdout;
        parse_project_resources(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// Checks `repository` out under `workdir` through the daemon, or finds the checkout an earlier
    /// run of the issue left there, and returns its path. What the CLI says about the checkout, such
    /// as its branch, goes to stderr.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn checkout(
        &self,
        workdir: &Path,
        repository: &Repository,
    ) -> Result<PathBuf, MulticaError> {
        let mut args = vec!["repo", "checkout", repository.url.as_str()];
        if let Some(pinned) = &repository.pinned_ref {
            args.extend(["--ref", pinned.as_str()]);
        }
        let answer = self.call_within(&args, Some(workdir), None, CHECKOUT_LIMIT)?;
        if !answer.stderr.is_empty() {
            eprintln!("{}", answer.stderr);
        }
        match answer.stdout.trim() {
            "" => Err(ParseError("it printed no path".to_owned()).into_multica(&args)),
            path => Ok(workdir.join(path)),
        }
    }

    /// Posts `content` on `issue`, under `reply_to` when it answers that comment.
    ///
    /// # Errors
    ///
    /// Returns why the CLI did not post it, or that it posted and printed what this Steprail
    /// cannot read.
    pub fn comment(
        &self,
        issue: &IssueId,
        reply_to: Option<&CommentId>,
        content: &str,
    ) -> Result<PostedComment, MulticaError> {
        self.post_comment(issue, reply_to, content, None)
    }

    /// Posts `content` on `issue` with `files` attached, each a path relative to `dir`, since the
    /// CLI attaches only files inside the folder it runs in. A link in `content` to one of those
    /// paths, such as `![before](./before/1.png)`, shows the uploaded file in its place.
    ///
    /// # Errors
    ///
    /// Returns why the CLI did not post it, or that it posted and printed what this Steprail
    /// cannot read.
    pub fn comment_attaching(
        &self,
        issue: &IssueId,
        reply_to: Option<&CommentId>,
        content: &str,
        dir: &Path,
        files: &[String],
    ) -> Result<PostedComment, MulticaError> {
        self.post_comment(issue, reply_to, content, Some((dir, files)))
    }

    /// Posts `content` on `issue`, as a reply to `reply_to` when given, once for `key`: posted again
    /// with the same key by the same author within 7 days, Multica returns the comment already
    /// posted and notifies nobody again. A key is at most 255 characters.
    ///
    /// # Errors
    ///
    /// Returns why the CLI did not post it, or that it posted and printed what this Steprail
    /// cannot read.
    pub fn comment_once(
        &self,
        issue: &IssueId,
        reply_to: Option<&CommentId>,
        content: &str,
        key: &str,
    ) -> Result<PostedComment, MulticaError> {
        within_comment_limit(content)?;
        let mut args = vec![
            "issue",
            "comment",
            "add",
            issue.as_ref(),
            "--content-stdin",
            "--idempotency-key",
            key,
            "--output",
            "json",
        ];
        if let Some(parent) = reply_to {
            args.extend(["--parent", parent.as_ref()]);
        }
        let stdout = self.call(&args, None, Some(content))?.stdout;
        parse_posted_comment(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// Replaces the content of `comment`, which must still be at the revision it was posted at.
    ///
    /// # Errors
    ///
    /// Returns why the CLI did not update it, such as a revision that moved on.
    pub fn update_comment(
        &self,
        comment: &PostedComment,
        content: &str,
    ) -> Result<PostedComment, MulticaError> {
        within_comment_limit(content)?;
        let revision = comment.revision.to_string();
        let args = [
            "issue",
            "comment",
            "update",
            comment.id.as_ref(),
            "--expected-revision",
            revision.as_str(),
            "--content-stdin",
            "--output",
            "json",
        ];
        let stdout = self.call(&args, None, Some(content))?.stdout;
        parse_posted_comment(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// Resolves the thread of `comment` on it, which any member who can see the issue may do: the
    /// thread folds away as concluded, and a comment of it resolved before is no longer.
    ///
    /// # Errors
    ///
    /// Returns why the CLI did not resolve it, such as a comment that was deleted.
    pub fn resolve_comment(&self, comment: &CommentId) -> Result<(), MulticaError> {
        let args = [
            "issue",
            "comment",
            "resolve",
            comment.as_ref(),
            "--output",
            "json",
        ];
        self.call(&args, None, None).map(drop)
    }

    fn post_comment(
        &self,
        issue: &IssueId,
        reply_to: Option<&CommentId>,
        content: &str,
        attached: Option<(&Path, &[String])>,
    ) -> Result<PostedComment, MulticaError> {
        within_comment_limit(content)?;
        let mut args = vec![
            "issue",
            "comment",
            "add",
            issue.as_ref(),
            "--content-stdin",
            "--output",
            "json",
        ];
        if let Some(parent) = reply_to {
            args.extend(["--parent", parent.as_ref()]);
        }
        let dir = attached.map(|(dir, files)| {
            for file in files {
                args.extend(["--attachment", file.as_str()]);
            }
            dir
        });
        let stdout = self.call(&args, dir, Some(content))?.stdout;
        parse_posted_comment(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// Runs the CLI with `args`. What a call that succeeds writes to stderr is returned, not
    /// printed: most of it, such as a pagination hint, says nothing to whoever reads Steprail's
    /// stderr.
    fn call(
        &self,
        args: &[&str],
        workdir: Option<&Path>,
        input: Option<&str>,
    ) -> Result<Answer, MulticaError> {
        self.call_within(args, workdir, input, LIMIT)
    }

    /// Runs the CLI with `args`, in `workdir` when given, with `input` as its stdin, stopping it
    /// and everything it started once it runs past `limit`.
    fn call_within(
        &self,
        args: &[&str],
        workdir: Option<&Path>,
        input: Option<&str>,
        limit: Duration,
    ) -> Result<Answer, MulticaError> {
        let mut command = Command::new(&self.program);
        command.args(args);
        if let Some(workdir) = workdir {
            command.current_dir(workdir);
        }
        let output = match output_within(&mut command, input.map(str::as_bytes), limit) {
            Ok(Captured::Exited(output)) => output,
            Ok(Captured::TimedOut) => {
                return Err(MulticaError::TimedOut {
                    command: args.join(" "),
                    limit,
                });
            }
            Err(cause) => {
                return Err(MulticaError::Spawn {
                    program: self.program.display().to_string(),
                    cause,
                });
            }
        };
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        if !output.status.success() {
            return Err(MulticaError::Failed {
                command: args.join(" "),
                status: output.status,
                stderr,
            });
        }
        let stdout = String::from_utf8(output.stdout).map_err(|_| MulticaError::Output {
            command: args.join(" "),
            reason: "it is not UTF-8".to_owned(),
        })?;
        Ok(Answer { stdout, stderr })
    }
}

/// What a call that succeeded printed.
struct Answer {
    stdout: String,
    stderr: String,
}

/// Why an answer did not parse, before it is tied to the command that printed it.
#[derive(Debug, PartialEq, Eq)]
struct ParseError(String);

enum RunIssueError {
    Parse(ParseError),
    NotListed(RunId),
}

impl ParseError {
    fn into_multica(self, args: &[&str]) -> MulticaError {
        MulticaError::Output {
            command: args.join(" "),
            reason: self.0,
        }
    }
}

impl RunIssueError {
    fn into_multica(self, args: &[&str]) -> MulticaError {
        match self {
            Self::Parse(error) => error.into_multica(args),
            Self::NotListed(run) => MulticaError::RunNotListed { run },
        }
    }
}

fn json<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, ParseError> {
    serde_json::from_str(text).map_err(|error| ParseError(error.to_string()))
}

fn present(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.trim().is_empty())
}

#[derive(Deserialize)]
struct ListedRun {
    id: String,
    issue_id: Option<String>,
    trigger_comment_id: Option<String>,
    status: String,
}

fn parse_agent_runs(text: &str) -> Result<Vec<AgentRun>, ParseError> {
    let runs: Vec<ListedRun> = json(text)?;
    Ok(runs
        .into_iter()
        .map(|run| AgentRun {
            id: RunId(run.id),
            issue: present(run.issue_id).map(IssueId),
            state: run_state(run.status),
        })
        .collect())
}

fn run_state(status: String) -> RunState {
    match status.as_str() {
        "completed" => RunState::Completed,
        "failed" => RunState::Failed,
        "cancelled" => RunState::Cancelled,
        _ => RunState::InFlight(status),
    }
}

#[derive(Deserialize)]
struct ListedIssueRun {
    agent_id: String,
    status: String,
    created_at: String,
    completed_at: Option<String>,
    failure_reason: Option<String>,
    error: Option<String>,
}

fn parse_issue_runs(text: &str) -> Result<Vec<IssueRun>, ParseError> {
    let runs: Vec<ListedIssueRun> = json(text)?;
    runs.into_iter()
        .map(|run| {
            Ok(IssueRun {
                agent: AgentId(run.agent_id),
                created_at: timestamp(&run.created_at, || "a run's `created_at`".to_owned())?,
                completed_at: present(run.completed_at)
                    .map(|at| timestamp(&at, || "a run's `completed_at`".to_owned()))
                    .transpose()?,
                failure: present(run.failure_reason).or_else(|| present(run.error)),
                state: run_state(run.status),
            })
        })
        .collect()
}

#[derive(Deserialize)]
struct ListedMember {
    user_id: String,
    name: String,
}

fn parse_members(text: &str) -> Result<Vec<Named<UserId>>, ParseError> {
    let members: Vec<ListedMember> = json(text)?;
    Ok(members
        .into_iter()
        .map(|member| Named {
            id: UserId(member.user_id),
            name: member.name,
        })
        .collect())
}

#[derive(Deserialize)]
struct ListedNamed {
    id: String,
    name: String,
}

fn parse_named<Id>(text: &str, id: fn(String) -> Id) -> Result<Vec<Named<Id>>, ParseError> {
    let listed: Vec<ListedNamed> = json(text)?;
    Ok(listed
        .into_iter()
        .map(|named| Named {
            id: id(named.id),
            name: named.name,
        })
        .collect())
}

#[derive(Deserialize)]
struct ListedProject {
    id: String,
    title: String,
    visibility: String,
    #[serde(default)]
    workflow_id: Option<String>,
}

impl From<ListedProject> for Project {
    fn from(project: ListedProject) -> Self {
        Self {
            id: ProjectId(project.id),
            title: project.title,
            visibility: match project.visibility.as_str() {
                "workspace" => Visibility::Workspace,
                "private" => Visibility::Private,
                _ => Visibility::Other(project.visibility),
            },
            workflow: project.workflow_id.map(WorkflowId),
        }
    }
}

fn parse_projects(text: &str) -> Result<Vec<Project>, ParseError> {
    let projects: Vec<ListedProject> = json(text)?;
    Ok(projects.into_iter().map(Project::from).collect())
}

#[derive(Deserialize)]
struct ListedDoc {
    id: String,
    title: String,
    revision: u64,
    #[serde(default)]
    content: String,
}

fn parse_doc(text: &str) -> Result<Doc, ParseError> {
    let doc: ListedDoc = json(text)?;
    Ok(Doc {
        id: DocId(doc.id),
        title: doc.title,
        revision: doc.revision,
        content: doc.content,
    })
}

fn parse_run_issue(text: &str, run: &RunId) -> Result<Option<RunIssue>, RunIssueError> {
    let runs: Vec<ListedRun> = json(text).map_err(RunIssueError::Parse)?;
    let listed = runs
        .into_iter()
        .find(|listed| listed.id == run.as_ref())
        .ok_or_else(|| RunIssueError::NotListed(run.clone()))?;
    Ok(present(listed.issue_id).map(|issue| RunIssue {
        issue: IssueId(issue),
        trigger_comment: present(listed.trigger_comment_id).map(CommentId),
    }))
}

#[derive(Deserialize)]
struct ListedIssue {
    id: String,
    identifier: String,
    number: u32,
    title: String,
    description: Option<String>,
    status: String,
    project_id: Option<String>,
    #[serde(default)]
    priority: String,
    assignee_type: Option<String>,
    assignee_id: Option<String>,
    parent_issue_id: Option<String>,
    stage: Option<u32>,
    #[serde(default)]
    blocked_by: Vec<ListedBlocker>,
    /// Only an issue read by itself has it.
    blocking: Option<Vec<ListedBlocker>>,
    last_activity_at: Option<String>,
    #[serde(default)]
    metadata: BTreeMap<String, serde_json::Value>,
}

/// The issue at the other end of a wait, as `blocked_by` and `blocking` list it.
#[derive(Deserialize)]
struct ListedBlocker {
    id: String,
    identifier: String,
    #[serde(default)]
    title: String,
    closed: bool,
    #[serde(default)]
    via: String,
}

#[derive(Deserialize)]
struct ListedIssuePage {
    issues: Vec<ListedIssue>,
    #[serde(default)]
    has_more: bool,
}

/// An issue's sub-issues as `issue children` groups them: those of each stage, then those in none.
#[derive(Deserialize)]
struct ListedSubIssues {
    stages: Vec<ListedStage>,
    unstaged: Vec<ListedIssue>,
}

#[derive(Deserialize)]
struct ListedStage {
    issues: Vec<ListedIssue>,
}

fn parse_sub_issues(text: &str) -> Result<Vec<Issue>, ParseError> {
    let listed: ListedSubIssues = json(text)?;
    listed
        .stages
        .into_iter()
        .flat_map(|stage| stage.issues)
        .chain(listed.unstaged)
        .map(issue_from)
        .collect()
}

fn parse_issue(text: &str) -> Result<Issue, ParseError> {
    issue_from(json(text)?)
}

fn parse_issue_page(text: &str) -> Result<(Vec<Issue>, bool), ParseError> {
    let page: ListedIssuePage = json(text)?;
    let issues = page
        .issues
        .into_iter()
        .map(issue_from)
        .collect::<Result<_, _>>()?;
    Ok((issues, page.has_more))
}

fn issue_from(issue: ListedIssue) -> Result<Issue, ParseError> {
    let (Some(id), Some(key)) = (present(Some(issue.id)), present(Some(issue.identifier))) else {
        return Err(ParseError(
            "the issue has a blank `id` or `identifier`".to_owned(),
        ));
    };
    let assignee = match (present(issue.assignee_type), present(issue.assignee_id)) {
        (Some(kind), Some(assignee)) => Some(match kind.as_str() {
            "member" => Assignee::Member(UserId(assignee)),
            "agent" => Assignee::Agent(AgentId(assignee)),
            "squad" => Assignee::Squad(SquadId(assignee)),
            _ => Assignee::Other(kind),
        }),
        _ => None,
    };
    let last_activity_at = present(issue.last_activity_at)
        .map(|at| timestamp(&at, || format!("issue {key} `last_activity_at`")))
        .transpose()?;
    let metadata = issue
        .metadata
        .into_iter()
        .map(|(name, value)| {
            let value = match value {
                serde_json::Value::String(text) => MetadataValue::String(text),
                serde_json::Value::Number(number) => MetadataValue::Number(number),
                serde_json::Value::Bool(flag) => MetadataValue::Bool(flag),
                other => {
                    return Err(ParseError(format!(
                        "issue {key} holds `{other}` under the metadata key `{name}`, which is not a string, a number or a bool"
                    )));
                }
            };
            Ok((name, value))
        })
        .collect::<Result<_, _>>()?;
    Ok(Issue {
        priority: match issue.priority.as_str() {
            "urgent" => Priority::Urgent,
            "high" => Priority::High,
            "medium" => Priority::Medium,
            "low" => Priority::Low,
            "none" | "" => Priority::None,
            other => Priority::Other(other.to_owned()),
        },
        assignee,
        parent: present(issue.parent_issue_id).map(IssueId),
        stage: issue.stage,
        blockers: issue
            .blocked_by
            .into_iter()
            .map(|blocker| Blocker {
                issue: IssueId(blocker.id),
                key: IssueKey(blocker.identifier),
                title: blocker.title,
                closed: blocker.closed,
                by_stage: blocker.via == "stage",
            })
            .collect(),
        dependents: issue.blocking.map(|blocking| {
            blocking
                .into_iter()
                .map(|dependent| Dependent {
                    issue: IssueId(dependent.id),
                    key: IssueKey(dependent.identifier),
                    title: dependent.title,
                    closed: dependent.closed,
                })
                .collect()
        }),
        last_activity_at,
        metadata,
        id: IssueId(id),
        key: IssueKey(key),
        number: IssueNumber(issue.number),
        title: issue.title,
        description: issue.description.unwrap_or_default(),
        status: StatusKey(issue.status),
        project: present(issue.project_id).map(ProjectId),
    })
}

fn timestamp(value: &str, what: impl FnOnce() -> String) -> Result<jiff::Timestamp, ParseError> {
    value.parse().map_err(|error| {
        ParseError(format!(
            "{} has {value:?}, which is not a time: {error}",
            what()
        ))
    })
}

fn actor(kind: &str, id: &str, name: Option<String>) -> Result<Actor, ParseError> {
    let id = present(Some(id.to_owned()));
    match kind {
        "member" => id
            .map(|user| Actor::Member {
                user: UserId(user),
                name: present(name),
            })
            .ok_or_else(|| ParseError("a member is recorded without an id".to_owned())),
        "agent" => id
            .map(|agent| Actor::Agent(AgentId(agent)))
            .ok_or_else(|| ParseError("an agent is recorded without an id".to_owned())),
        "system" => Ok(Actor::System),
        other => Ok(Actor::Other(other.to_owned())),
    }
}

#[derive(Deserialize)]
struct ListedComment {
    id: String,
    author_type: String,
    #[serde(default)]
    author_id: String,
    parent_id: Option<String>,
    content: String,
    created_at: String,
    updated_at: String,
    deleted_at: Option<String>,
    resolved_at: Option<String>,
    revision: Option<u64>,
}

fn parse_comments(text: &str) -> Result<Vec<Comment>, ParseError> {
    let comments: Vec<ListedComment> = json(text)?;
    comments
        .into_iter()
        .map(|comment| {
            Ok(Comment {
                created_at: timestamp(&comment.created_at, || {
                    format!("comment {} `created_at`", comment.id)
                })?,
                updated_at: timestamp(&comment.updated_at, || {
                    format!("comment {} `updated_at`", comment.id)
                })?,
                author: actor(&comment.author_type, &comment.author_id, None)?,
                parent: present(comment.parent_id).map(CommentId),
                content: comment.content,
                deleted: comment.deleted_at.is_some(),
                resolved: comment.resolved_at.is_some(),
                revision: comment.revision,
                id: CommentId(comment.id),
            })
        })
        .collect()
}

#[derive(Deserialize)]
struct ListedEntry {
    #[serde(rename = "type")]
    kind: String,
    id: String,
    actor_type: String,
    #[serde(default)]
    actor_id: String,
    actor_name: Option<String>,
    created_at: String,
    action: Option<String>,
    details: Option<serde_json::Value>,
    content: Option<String>,
    parent_id: Option<String>,
    updated_at: Option<String>,
    deleted_at: Option<String>,
    resolved_at: Option<String>,
    revision: Option<u64>,
}

#[derive(Deserialize)]
struct StatusDetails {
    from: String,
    to: String,
}

fn parse_timeline(text: &str) -> Result<Vec<TimelineEntry>, ParseError> {
    let entries: Vec<ListedEntry> = json(text)?;
    let mut read = Vec::new();
    for entry in entries {
        let at = timestamp(&entry.created_at, || {
            format!("timeline entry {} `created_at`", entry.id)
        })?;
        match (entry.kind.as_str(), entry.action.as_deref()) {
            ("comment", _) => {
                let updated_at = entry.updated_at.as_deref().ok_or_else(|| {
                    ParseError(format!("comment {} has no `updated_at`", entry.id))
                })?;
                read.push(TimelineEntry::Comment(Comment {
                    author: actor(&entry.actor_type, &entry.actor_id, entry.actor_name)?,
                    parent: present(entry.parent_id).map(CommentId),
                    content: entry.content.unwrap_or_default(),
                    created_at: at,
                    updated_at: timestamp(updated_at, || {
                        format!("comment {} `updated_at`", entry.id)
                    })?,
                    deleted: entry.deleted_at.is_some(),
                    resolved: entry.resolved_at.is_some(),
                    revision: entry.revision,
                    id: CommentId(entry.id),
                }));
            }
            ("activity", Some("status_changed")) => {
                let details: StatusDetails = entry
                    .details
                    .map(serde_json::from_value)
                    .transpose()
                    .map_err(|error| ParseError(format!("status change {}: {error}", entry.id)))?
                    .ok_or_else(|| {
                        ParseError(format!("status change {} has no `details`", entry.id))
                    })?;
                let (Some(from), Some(to)) =
                    (present(Some(details.from)), present(Some(details.to)))
                else {
                    return Err(ParseError(format!(
                        "status change {} has a blank `from` or `to`",
                        entry.id
                    )));
                };
                read.push(TimelineEntry::StatusChanged(StatusChange {
                    id: ActivityId(entry.id),
                    by: actor(&entry.actor_type, &entry.actor_id, entry.actor_name)?,
                    from: StatusKey(from),
                    to: StatusKey(to),
                    at,
                }));
            }
            _ => {}
        }
    }
    Ok(read)
}

#[derive(Deserialize)]
struct ListedStatus {
    key: String,
    category: String,
}

/// The statuses `issue-status list` prints. Multica sends each one's category as the built-in
/// status whose lifecycle it shares (its `WireCategory`): a built-in status's own key, and for a
/// custom one `todo`, `in_progress`, `done` or `cancelled`. The lifecycle names it keeps inside
/// (`unstarted`, `started`, `done`, `closed`) do not reach the CLI.
fn parse_status_catalog(text: &str) -> Result<StatusCatalog, ParseError> {
    let statuses: Vec<ListedStatus> = json(text)?;
    let mut categories = BTreeMap::new();
    for status in statuses {
        let Some(key) = present(Some(status.key)) else {
            return Err(ParseError("a status has a blank `key`".to_owned()));
        };
        let category = match status.category.as_str() {
            "backlog" | "todo" => StatusCategory::Unstarted,
            "in_progress" | "in_review" | "blocked" => StatusCategory::Started,
            "done" => StatusCategory::Done,
            "cancelled" => StatusCategory::Closed,
            other => StatusCategory::Other(other.to_owned()),
        };
        if categories
            .insert(StatusKey(key.clone()), category)
            .is_some()
        {
            return Err(ParseError(format!("the status `{key}` is listed twice")));
        }
    }
    Ok(StatusCatalog { categories })
}

#[derive(Deserialize)]
struct ListedUser {
    id: String,
    name: String,
}

fn parse_user(text: &str) -> Result<User, ParseError> {
    let user: ListedUser = json(text)?;
    let id =
        present(Some(user.id)).ok_or_else(|| ParseError("the user has a blank `id`".to_owned()))?;
    Ok(User {
        id: UserId(id),
        name: user.name,
    })
}

#[derive(Deserialize)]
struct ListedSquad {
    leader_id: Option<String>,
}

fn parse_squad_leader(text: &str) -> Result<AgentId, ParseError> {
    let squad: ListedSquad = json(text)?;
    present(squad.leader_id)
        .map(AgentId)
        .ok_or_else(|| ParseError("the squad has no `leader_id`".to_owned()))
}

#[derive(Deserialize)]
struct ListedSquadMember {
    member_type: String,
    member_id: String,
}

fn parse_squad_members(text: &str) -> Result<Vec<SquadMember>, ParseError> {
    let listed: Vec<ListedSquadMember> = json(text)?;
    Ok(listed
        .into_iter()
        .map(|member| match member.member_type.as_str() {
            "agent" => SquadMember::Agent(AgentId(member.member_id)),
            "member" => SquadMember::Member(UserId(member.member_id)),
            _ => SquadMember::Other(member.member_type),
        })
        .collect())
}

#[derive(Deserialize)]
struct ListedPostedComment {
    id: String,
    revision: u64,
}

fn parse_posted_comment(text: &str) -> Result<PostedComment, ParseError> {
    let posted: ListedPostedComment = json(text)?;
    let id = present(Some(posted.id))
        .ok_or_else(|| ParseError("the comment has a blank `id`".to_owned()))?;
    Ok(PostedComment {
        id: CommentId(id),
        revision: posted.revision,
    })
}

#[derive(Deserialize)]
struct ListedResource {
    resource_type: String,
    #[serde(default)]
    resource_ref: serde_json::Value,
}

#[derive(Deserialize)]
struct RepositoryRef {
    url: Option<String>,
    #[serde(rename = "ref")]
    pinned_ref: Option<String>,
}

fn parse_project_resources(text: &str) -> Result<Vec<ProjectResource>, ParseError> {
    let listed: Vec<ListedResource> = json(text)?;
    listed
        .into_iter()
        .map(|resource| match resource.resource_type.as_str() {
            "github_repo" => {
                let reference: RepositoryRef = serde_json::from_value(resource.resource_ref)
                    .map_err(|error| ParseError(format!("a `github_repo` resource: {error}")))?;
                let url = present(reference.url).ok_or_else(|| {
                    ParseError("a `github_repo` resource has no `url`".to_owned())
                })?;
                Ok(ProjectResource::Repository(Repository {
                    url: url.trim().to_owned(),
                    pinned_ref: present(reference.pinned_ref)
                        .map(|pinned| pinned.trim().to_owned()),
                }))
            }
            "local_directory" => Ok(ProjectResource::LocalDirectory),
            other => Ok(ProjectResource::Other(other.to_owned())),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(id: &str) -> RunId {
        RunId(id.to_owned())
    }

    fn project(id: &str, title: &str) -> Project {
        Project {
            id: ProjectId(id.to_owned()),
            title: title.to_owned(),
            visibility: Visibility::Workspace,
            workflow: None,
        }
    }

    #[test]
    fn a_listed_project_says_whether_it_follows_a_workflow_of_its_own() {
        let listed = parse_projects(
            r#"[{"id": "p-1", "title": "App", "visibility": "workspace", "workflow_id": null},
                {"id": "p-2", "title": "Web", "visibility": "private", "workflow_id": "wf-1"}]"#,
        )
        .unwrap();
        assert_eq!(listed[0].workflow, None);
        assert_eq!(listed[1].workflow, Some(WorkflowId("wf-1".to_owned())));
    }

    #[test]
    fn a_project_is_named_by_the_start_of_its_id_or_by_its_title() {
        let projects = [
            project("caeb3d37-c8e9", "Steprail 도입 시험"),
            project("0c1a2b3c-d4e5", "App"),
        ];
        let named = |name| Project::named(&projects, name).unwrap().id;
        assert_eq!(named("caeb3d37").as_ref(), "caeb3d37-c8e9");
        assert_eq!(named("CAEB3D37-C8").as_ref(), "caeb3d37-c8e9");
        assert_eq!(named(" Steprail 도입 시험 ").as_ref(), "caeb3d37-c8e9");
        assert_eq!(named("app").as_ref(), "0c1a2b3c-d4e5");
    }

    #[test]
    fn a_member_is_named_by_the_start_of_their_user_id_or_by_their_name_and_never_guessed() {
        let member = |id: &str, name: &str| Named {
            id: UserId(id.to_owned()),
            name: name.to_owned(),
        };
        let members = [
            member("e0ad7f39-2afa", "Kim Minji"),
            member("e0b1c2d3-4e5f", "Lee"),
            member("9f8e7d6c-5b4a", "kim"),
        ];
        let named = |name| Named::member(&members, name).unwrap().id;
        assert_eq!(named("e0ad").as_ref(), "e0ad7f39-2afa");
        assert_eq!(named(" kim minji ").as_ref(), "e0ad7f39-2afa");
        assert_eq!(named("LEE").as_ref(), "e0b1c2d3-4e5f");
        let refused = |name| Named::member(&members, name).unwrap_err().to_string();
        assert_eq!(
            refused("Park"),
            r#"no member of the workspace has the name "Park" or a user id beginning with it; the members are e0ad7f39-2afa "Kim Minji", e0b1c2d3-4e5f "Lee", 9f8e7d6c-5b4a "kim""#
        );
        assert!(
            refused("Kim M").starts_with("no member"),
            "a part of a name names no one"
        );
        assert_eq!(
            refused("e0"),
            r#""e0" names e0ad7f39-2afa "Kim Minji", e0b1c2d3-4e5f "Lee": give more of the user id of the one you mean"#
        );
    }

    #[test]
    fn a_name_no_project_or_several_answer_to_is_refused_with_the_projects_to_choose_from() {
        let projects = [
            project("ab12-1", "App"),
            project("ab34-2", "Web"),
            project("cd56-3", "ab12"),
        ];
        let refused = |name| Project::named(&projects, name).unwrap_err().to_string();
        assert_eq!(
            refused("Steprail"),
            r#"no project you can see has the title "Steprail" or an id beginning with it; the projects are ab12-1 "App", ab34-2 "Web", cd56-3 "ab12""#
        );
        assert!(refused("").starts_with("no project you can see"));
        assert_eq!(
            refused("ab"),
            r#""ab" names ab12-1 "App", ab34-2 "Web": give more of the id of the one you mean"#
        );
        assert_eq!(
            refused("AB12"),
            r#""AB12" names ab12-1 "App", cd56-3 "ab12": give more of the id of the one you mean"#,
            "the start of one id and the title of another do not outrank each other"
        );
    }

    #[test]
    fn the_run_is_found_among_its_agent_runs() {
        let listing = r#"[
            {"id": "run-2", "issue_id": "issue-9", "status": "running", "trigger_comment_id": "comment-4", "attempt": 1},
            {"id": "run-1", "issue_id": "issue-8", "status": "completed"},
            {"id": "run-0", "issue_id": "", "status": "completed"}
        ]"#;
        assert_eq!(
            parse_run_issue(listing, &run("run-2")).ok(),
            Some(Some(RunIssue {
                issue: IssueId("issue-9".to_owned()),
                trigger_comment: Some(CommentId("comment-4".to_owned())),
            }))
        );
        assert_eq!(
            parse_run_issue(listing, &run("run-1")).ok(),
            Some(Some(RunIssue {
                issue: IssueId("issue-8".to_owned()),
                trigger_comment: None,
            }))
        );
        assert_eq!(parse_run_issue(listing, &run("run-0")).ok(), Some(None));
        assert!(matches!(
            parse_run_issue(listing, &run("run-7")),
            Err(RunIssueError::NotListed(missing)) if missing == run("run-7")
        ));
        assert!(matches!(
            parse_run_issue(r#"{"runs": []}"#, &run("run-2")),
            Err(RunIssueError::Parse(_))
        ));
    }

    #[test]
    fn an_agent_s_runs_say_where_they_are() {
        let listing = r#"[
            {"id": "run-3", "issue_id": "issue-9", "status": "running"},
            {"id": "run-2", "issue_id": "issue-9", "status": "completed"},
            {"id": "run-1", "issue_id": "", "status": "cancelled"},
            {"id": "run-0", "issue_id": "issue-8", "status": "failed"}
        ]"#;
        let runs = parse_agent_runs(listing).unwrap();
        let read: Vec<(&str, Option<&str>, &RunState)> = runs
            .iter()
            .map(|run| {
                (
                    run.id.as_ref(),
                    run.issue.as_ref().map(AsRef::as_ref),
                    &run.state,
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                (
                    "run-3",
                    Some("issue-9"),
                    &RunState::InFlight("running".to_owned())
                ),
                ("run-2", Some("issue-9"), &RunState::Completed),
                ("run-1", None, &RunState::Cancelled),
                ("run-0", Some("issue-8"), &RunState::Failed),
            ]
        );
    }

    #[test]
    fn an_issue_reads_with_or_without_a_project() {
        let issue = r#"{"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "description": "Steps", "status": "todo", "project_id": "project-3", "priority": "none"}"#;
        assert_eq!(
            parse_issue(issue),
            Ok(Issue {
                id: IssueId("issue-9".to_owned()),
                key: IssueKey("APP-12".to_owned()),
                number: IssueNumber(12),
                title: "Sign-in".to_owned(),
                description: "Steps".to_owned(),
                status: StatusKey::todo(),
                project: Some(ProjectId("project-3".to_owned())),
                priority: Priority::None,
                assignee: None,
                parent: None,
                stage: None,
                blockers: Vec::new(),
                dependents: None,
                last_activity_at: None,
                metadata: BTreeMap::new(),
            })
        );
        let bare = r#"{"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "description": null, "status": "todo", "project_id": null}"#;
        let parsed = parse_issue(bare).unwrap();
        assert_eq!((parsed.description.as_str(), parsed.project), ("", None));
        for blank in [
            r#"{"id": " ", "identifier": "APP-12", "number": 12, "title": "x", "status": "todo"}"#,
            r#"{"id": "issue-9", "identifier": "", "number": 12, "title": "x", "status": "todo"}"#,
        ] {
            assert_eq!(
                parse_issue(blank),
                Err(ParseError(
                    "the issue has a blank `id` or `identifier`".to_owned()
                ))
            );
        }
    }

    #[test]
    fn an_issue_read_by_itself_names_the_issues_waiting_on_it_and_a_listed_one_does_not() {
        let detail = r#"{"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "status": "todo",
            "blocked_by": [], "blocking": [{"id": "issue-20", "identifier": "WEB-3", "title": "Login page", "status": "todo", "via": "manual", "closed": false},
                                           {"id": "issue-21", "identifier": "WEB-4", "title": "Old page", "status": "done", "via": "manual", "closed": true}]}"#;
        let read = parse_issue(detail).unwrap().dependents.unwrap();
        let dependents: Vec<(&str, &str, bool)> = read
            .iter()
            .map(|dependent| {
                (
                    dependent.issue.as_ref(),
                    dependent.key.as_ref(),
                    dependent.closed,
                )
            })
            .collect();
        assert_eq!(
            dependents,
            [("issue-20", "WEB-3", false), ("issue-21", "WEB-4", true)]
        );
        let unread = r#"{"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "status": "todo", "blocked_by": []}"#;
        assert_eq!(parse_issue(unread).unwrap().dependents, None);
    }

    fn member(user: &str, name: Option<&str>) -> Actor {
        Actor::Member {
            user: UserId(user.to_owned()),
            name: name.map(str::to_owned),
        }
    }

    fn status(key: &str) -> StatusKey {
        StatusKey(key.to_owned())
    }

    #[test]
    fn an_issue_s_sub_issues_are_read_from_its_stages_and_from_outside_them() {
        let children = r#"{"total": 3, "stages": [
            {"stage": 1, "total": 1, "done": 1, "issues": [
                {"id": "issue-11", "identifier": "APP-11", "number": 11, "title": "Tokens", "status": "done", "parent_issue_id": "issue-9", "stage": 1}]}],
          "unstaged": [
            {"id": "issue-12", "identifier": "APP-12", "number": 12, "title": "Form", "status": "cancelled", "parent_issue_id": "issue-9"},
            {"id": "issue-13", "identifier": "APP-13", "number": 13, "title": "Docs", "status": "todo", "parent_issue_id": "issue-9"}]}"#;
        let statuses: Vec<(String, String)> = parse_sub_issues(children)
            .unwrap()
            .into_iter()
            .map(|issue| (issue.key.to_string(), issue.status.to_string()))
            .collect();
        assert_eq!(
            statuses,
            [
                ("APP-11".to_owned(), "done".to_owned()),
                ("APP-12".to_owned(), "cancelled".to_owned()),
                ("APP-13".to_owned(), "todo".to_owned()),
            ]
        );
    }

    #[test]
    fn a_page_of_issues_keeps_their_place_in_the_plan_of_work() {
        let page = r#"{"issues": [
            {"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "status": "in_progress", "status_category": "in_progress",
             "priority": "high", "assignee_type": "agent", "assignee_id": "agent-1", "parent_issue_id": "issue-1", "stage": 2,
             "blocked_by": [{"id": "issue-7", "identifier": "APP-10", "title": "Accounts", "status": "done", "via": "stage", "closed": true},
                            {"id": "issue-8", "identifier": "APP-11", "title": "Tokens", "status": "todo", "via": "manual", "closed": false}],
             "last_activity_at": "2026-11-29T10:00:00Z"},
            {"id": "issue-10", "identifier": "APP-13", "number": 13, "title": "Docs", "status": "todo", "priority": "someday",
             "assignee_type": "squad", "assignee_id": "squad-1", "blocked_by": []}
        ], "total": 120, "has_more": true}"#;
        let (issues, more) = parse_issue_page(page).unwrap();
        assert!(more);
        let first = &issues[0];
        assert_eq!(
            (
                &first.priority,
                &first.assignee,
                first.parent.as_ref(),
                first.stage
            ),
            (
                &Priority::High,
                &Some(Assignee::Agent(AgentId("agent-1".to_owned()))),
                Some(&IssueId("issue-1".to_owned())),
                Some(2)
            )
        );
        let blockers: Vec<(&str, bool, bool)> = first
            .blockers
            .iter()
            .map(|blocker| (blocker.key.as_ref(), blocker.closed, blocker.by_stage))
            .collect();
        assert_eq!(blockers, [("APP-10", true, true), ("APP-11", false, false)]);
        assert_eq!(
            (&issues[1].priority, &issues[1].assignee),
            (
                &Priority::Other("someday".to_owned()),
                &Some(Assignee::Squad(SquadId::from("squad-1")))
            )
        );
        assert!(Priority::Urgent < Priority::Low && Priority::Low < Priority::None);
    }

    #[test]
    fn comments_keep_who_wrote_them_what_they_reply_to_when_they_changed_and_whether_they_conclude_their_thread()
     {
        let listing = r#"[
            {"id": "c1", "author_type": "member", "author_id": "u1", "content": "Please add tests", "type": "comment", "parent_id": null, "created_at": "2026-11-29T10:00:00+09:00", "updated_at": "2026-11-29T10:00:00+09:00", "revision": 1},
            {"id": "c2", "author_type": "agent", "author_id": "a1", "content": "Done", "parent_id": "c1", "created_at": "2026-11-29T11:00:00Z", "updated_at": "2026-11-29T11:05:00Z", "resolved_at": "2026-11-29T11:05:00Z", "revision": 3},
            {"id": "c3", "author_type": "bot", "author_id": "b1", "content": "", "created_at": "2026-11-29T12:00:00Z", "updated_at": "2026-11-29T12:00:00Z", "deleted_at": "2026-11-29T12:30:00Z"}
        ]"#;
        let comments = parse_comments(listing).unwrap();
        let read: Vec<(&Actor, Option<&str>, String, String, bool)> = comments
            .iter()
            .map(|comment| {
                (
                    &comment.author,
                    comment.parent.as_ref().map(AsRef::as_ref),
                    comment.created_at.to_string(),
                    comment.updated_at.to_string(),
                    comment.deleted,
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                (
                    &member("u1", None),
                    None,
                    "2026-11-29T01:00:00Z".to_owned(),
                    "2026-11-29T01:00:00Z".to_owned(),
                    false
                ),
                (
                    &Actor::Agent(AgentId("a1".to_owned())),
                    Some("c1"),
                    "2026-11-29T11:00:00Z".to_owned(),
                    "2026-11-29T11:05:00Z".to_owned(),
                    false
                ),
                (
                    &Actor::Other("bot".to_owned()),
                    None,
                    "2026-11-29T12:00:00Z".to_owned(),
                    "2026-11-29T12:00:00Z".to_owned(),
                    true
                ),
            ]
        );
        assert_eq!(
            comments
                .iter()
                .map(|comment| comment.resolved)
                .collect::<Vec<_>>(),
            [false, true, false]
        );
    }

    #[test]
    fn a_comment_without_a_time_or_an_author_id_is_refused() {
        let error = parse_comments(
            r#"[{"id": "c1", "author_type": "member", "author_id": "u1", "content": "x", "created_at": "", "updated_at": ""}]"#,
        )
        .unwrap_err();
        assert!(
            error.0.starts_with("comment c1 `created_at` has \"\""),
            "{error:?}"
        );
        for kind in ["member", "agent"] {
            let listing = format!(
                r#"[{{"id": "c1", "author_type": "{kind}", "author_id": " ", "content": "x", "created_at": "2026-11-29T10:00:00Z", "updated_at": "2026-11-29T10:00:00Z"}}]"#
            );
            let error = parse_comments(&listing).unwrap_err();
            assert!(
                error
                    .0
                    .ends_with(&format!("{kind} is recorded without an id")),
                "{error:?}"
            );
        }
    }

    #[test]
    fn the_timeline_keeps_comments_and_status_changes_in_its_order() {
        let timeline = r#"[
            {"type": "activity", "id": "e1", "actor_type": "member", "actor_id": "u1", "actor_name": "Kim", "created_at": "2026-11-29T10:00:00Z", "action": "created", "details": {}},
            {"type": "comment", "id": "c1", "actor_type": "agent", "actor_id": "a1", "created_at": "2026-11-29T10:01:00Z", "content": "<!-- plan -->", "updated_at": "2026-11-29T10:02:00Z", "revision": 2, "comment_type": "comment"},
            {"type": "activity", "id": "e2", "actor_type": "agent", "actor_id": "a1", "created_at": "2026-11-29T10:03:00Z", "action": "status_changed", "details": {"from": "todo", "to": "backlog"}},
            {"type": "activity", "id": "e3", "actor_type": "member", "actor_id": "u2", "actor_name": "Lee", "created_at": "2026-11-29T10:04:00Z", "action": "status_changed", "details": {"from": "backlog", "to": "todo"}},
            {"type": "activity", "id": "e4", "actor_type": "system", "actor_id": "", "created_at": "2026-11-29T10:05:00Z", "action": "status_changed", "details": {"from": "todo", "to": "done", "source": "pr_automation"}}
        ]"#;
        let at = |text: &str| text.parse::<jiff::Timestamp>().unwrap();
        assert_eq!(
            parse_timeline(timeline),
            Ok(vec![
                TimelineEntry::Comment(Comment {
                    id: CommentId("c1".to_owned()),
                    author: Actor::Agent(AgentId("a1".to_owned())),
                    parent: None,
                    content: "<!-- plan -->".to_owned(),
                    created_at: at("2026-11-29T10:01:00Z"),
                    updated_at: at("2026-11-29T10:02:00Z"),
                    deleted: false,
                    resolved: false,
                    revision: Some(2),
                }),
                TimelineEntry::StatusChanged(StatusChange {
                    id: ActivityId("e2".to_owned()),
                    by: Actor::Agent(AgentId("a1".to_owned())),
                    from: status("todo"),
                    to: status("backlog"),
                    at: at("2026-11-29T10:03:00Z"),
                }),
                TimelineEntry::StatusChanged(StatusChange {
                    id: ActivityId("e3".to_owned()),
                    by: member("u2", Some("Lee")),
                    from: status("backlog"),
                    to: status("todo"),
                    at: at("2026-11-29T10:04:00Z"),
                }),
                TimelineEntry::StatusChanged(StatusChange {
                    id: ActivityId("e4".to_owned()),
                    by: Actor::System,
                    from: status("todo"),
                    to: status("done"),
                    at: at("2026-11-29T10:05:00Z"),
                }),
            ])
        );
    }

    #[test]
    fn a_status_change_without_both_statuses_is_refused() {
        for details in [
            r#"{"from": "backlog"}"#,
            r#"{"from": "backlog", "to": " "}"#,
            "null",
        ] {
            let timeline = format!(
                r#"[{{"type": "activity", "id": "e1", "actor_type": "member", "actor_id": "u1", "created_at": "2026-11-29T10:00:00Z", "action": "status_changed", "details": {details}}}]"#
            );
            let error = parse_timeline(&timeline).unwrap_err();
            assert!(
                error.0.starts_with("status change e1"),
                "{details}: {error:?}"
            );
        }
    }

    #[test]
    fn only_leaving_backlog_for_a_status_that_is_not_finished_starts_work() {
        let catalog = parse_status_catalog(
            r#"[
                {"id": "s1", "key": "backlog", "name": "", "category": "backlog", "is_system": true},
                {"id": "s2", "key": "todo", "name": "", "category": "todo", "is_system": true},
                {"id": "s3", "key": "in_progress", "name": "", "category": "in_progress", "is_system": true},
                {"id": "s4", "key": "in_review", "name": "", "category": "in_review", "is_system": true},
                {"id": "s5", "key": "blocked", "name": "", "category": "blocked", "is_system": true},
                {"id": "s6", "key": "done", "name": "", "category": "done", "is_system": true},
                {"id": "s7", "key": "cancelled", "name": "", "category": "cancelled", "is_system": true},
                {"id": "s8", "key": "spec_review", "name": "Spec review", "category": "in_progress", "is_system": false},
                {"id": "s9", "key": "wont_do", "name": "Won't do", "category": "cancelled", "is_system": false, "archived_at": "2026-11-01T00:00:00Z"},
                {"id": "s10", "key": "triage", "name": "Triage", "category": "a_later_category", "is_system": false}
            ]"#,
        )
        .unwrap();
        let change = |from: &str, to: &str| StatusChange {
            id: ActivityId("e1".to_owned()),
            by: member("u1", None),
            from: status(from),
            to: status(to),
            at: jiff::Timestamp::UNIX_EPOCH,
        };
        assert_eq!(
            catalog.unfinished(),
            [
                "backlog",
                "blocked",
                "in_progress",
                "in_review",
                "spec_review",
                "todo"
            ]
            .map(status)
        );
        for (from, to) in [
            ("backlog", "todo"),
            ("backlog", "in_progress"),
            ("backlog", "blocked"),
            ("backlog", "spec_review"),
        ] {
            assert!(
                catalog.leaves_backlog_for_work(&change(from, to)),
                "{from} -> {to}"
            );
        }
        for (from, to) in [
            ("todo", "in_progress"),
            ("backlog", "backlog"),
            ("backlog", "done"),
            ("backlog", "cancelled"),
            ("backlog", "wont_do"),
            ("backlog", "triage"),
            ("backlog", "not_in_the_catalog"),
        ] {
            assert!(
                !catalog.leaves_backlog_for_work(&change(from, to)),
                "{from} -> {to}"
            );
        }
    }

    #[test]
    fn an_issue_s_metadata_keeps_each_value_s_kind_and_refuses_another_shape() {
        let issue = r#"{"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "status": "todo",
            "metadata": {"steprail.branch": "12", "pr_number": 12, "ready": true}}"#;
        let metadata = parse_issue(issue).unwrap().metadata;
        assert_eq!(
            metadata.into_iter().collect::<Vec<_>>(),
            [
                ("pr_number".to_owned(), MetadataValue::Number(12.into())),
                ("ready".to_owned(), MetadataValue::Bool(true)),
                (
                    "steprail.branch".to_owned(),
                    MetadataValue::String("12".to_owned())
                ),
            ]
        );
        let listed = r#"{"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "status": "todo", "metadata": {"steps": [1]}}"#;
        assert_eq!(
            parse_issue(listed),
            Err(ParseError(
                "issue APP-12 holds `[1]` under the metadata key `steps`, which is not a string, a number or a bool".to_owned()
            ))
        );
    }

    #[test]
    fn a_catalog_lists_every_status_and_those_of_unfinished_work() {
        let catalog = parse_status_catalog(
            r#"[{"key": "backlog", "category": "backlog"}, {"key": "done", "category": "done"}, {"key": "shelved", "category": "someday"}]"#,
        )
        .unwrap();
        assert_eq!(
            catalog.all(),
            [status("backlog"), status("done"), status("shelved")]
        );
        assert_eq!(catalog.unfinished(), [status("backlog")]);
    }

    #[test]
    fn a_metadata_filter_is_one_csv_field_holding_a_json_string() {
        assert_eq!(
            metadata_filter("steprail.branch", "plan/a,b"),
            r#""steprail.branch=""plan/a,b""""#
        );
        assert_eq!(
            metadata_filter("steprail.branch", "12"),
            r#""steprail.branch=""12""""#
        );
    }

    #[test]
    fn a_call_past_its_limit_is_stopped() {
        let started = std::time::Instant::now();
        assert!(matches!(
            Multica::new("sleep").call_within(&["30"], None, None, Duration::from_millis(500)),
            Err(MulticaError::TimedOut { .. })
        ));
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn a_catalog_listing_a_status_twice_is_refused() {
        assert_eq!(
            parse_status_catalog(
                r#"[{"key": "todo", "category": "todo"}, {"key": "todo", "category": "in_progress"}]"#
            ),
            Err(ParseError("the status `todo` is listed twice".to_owned()))
        );
    }

    #[test]
    fn the_signed_in_user_and_a_posted_comment_read_their_ids() {
        assert_eq!(
            parse_user(
                r#"{"id": "u1", "name": "Kim", "email": "kim@example.com", "language": "ko"}"#
            ),
            Ok(User {
                id: UserId("u1".to_owned()),
                name: "Kim".to_owned(),
            })
        );
        assert_eq!(
            parse_user(r#"{"id": "", "name": "Kim"}"#),
            Err(ParseError("the user has a blank `id`".to_owned()))
        );
        assert_eq!(
            parse_posted_comment(
                r#"{"id": "c1", "issue_id": "issue-9", "revision": 1, "content": "x"}"#
            ),
            Ok(PostedComment {
                id: CommentId("c1".to_owned()),
                revision: 1,
            })
        );
    }

    #[test]
    fn a_squad_s_leader_and_members_are_told_apart_by_kind() {
        assert_eq!(
            parse_squad_leader(r#"{"id": "squad-1", "name": "Web", "leader_id": "agent-1"}"#),
            Ok(AgentId::from("agent-1"))
        );
        assert!(parse_squad_leader(r#"{"id": "squad-1", "leader_id": ""}"#).is_err());
        assert_eq!(
            parse_squad_members(
                r#"[{"id": "m1", "squad_id": "squad-1", "member_type": "agent", "member_id": "agent-2", "role": "member"},
                    {"id": "m2", "squad_id": "squad-1", "member_type": "member", "member_id": "lee", "role": "member"},
                    {"id": "m3", "squad_id": "squad-1", "member_type": "team", "member_id": "t1", "role": "member"}]"#
            ),
            Ok(vec![
                SquadMember::Agent(AgentId::from("agent-2")),
                SquadMember::Member(UserId::from("lee")),
                SquadMember::Other("team".to_owned()),
            ])
        );
    }

    #[test]
    fn resources_are_told_apart_by_kind() {
        let listing = r#"[
            {"id": "r1", "resource_type": "github_repo", "resource_ref": {"url": " https://git.example.com/app.git ", "default_branch_hint": "main"}, "position": 0},
            {"id": "r2", "resource_type": "github_repo", "resource_ref": {"url": "git@git.example.com:infra.git", "ref": "release"}},
            {"id": "r3", "resource_type": "local_directory", "resource_ref": {"path": "/Users/someone/app"}},
            {"id": "r4", "resource_type": "notion_page", "resource_ref": {"page": "x"}}
        ]"#;
        assert_eq!(
            parse_project_resources(listing),
            Ok(vec![
                ProjectResource::Repository(Repository {
                    url: "https://git.example.com/app.git".to_owned(),
                    pinned_ref: None,
                }),
                ProjectResource::Repository(Repository {
                    url: "git@git.example.com:infra.git".to_owned(),
                    pinned_ref: Some("release".to_owned()),
                }),
                ProjectResource::LocalDirectory,
                ProjectResource::Other("notion_page".to_owned()),
            ])
        );
    }

    #[test]
    fn a_repository_without_a_url_is_refused() {
        let error = parse_project_resources(
            r#"[{"resource_type": "github_repo", "resource_ref": {"url": " "}}]"#,
        )
        .unwrap_err();
        assert_eq!(
            error,
            ParseError("a `github_repo` resource has no `url`".to_owned())
        );
    }

    #[test]
    fn an_issue_s_runs_say_where_they_are_and_why_one_failed() {
        let listing = r#"[
            {"agent_id": "agent-1", "status": "failed", "created_at": "2026-12-03T07:00:00Z",
             "completed_at": "2026-12-03T07:05:00Z", "failure_reason": "agent_error.process_failure",
             "error": "exit status 1"},
            {"agent_id": "agent-1", "status": "cancelled", "created_at": "2026-12-03T06:00:00Z",
             "completed_at": null, "error": "cancelled by a member"},
            {"agent_id": "agent-2", "status": "waiting_local_directory",
             "created_at": "2026-12-03T05:00:00Z", "completed_at": null, "error": null}
        ]"#;
        let runs = parse_issue_runs(listing).unwrap();
        let seen: Vec<(&RunState, Option<&str>)> = runs
            .iter()
            .map(|run| (&run.state, run.failure.as_deref()))
            .collect();
        assert_eq!(
            seen,
            [
                (&RunState::Failed, Some("agent_error.process_failure")),
                (&RunState::Cancelled, Some("cancelled by a member")),
                (
                    &RunState::InFlight("waiting_local_directory".to_owned()),
                    None
                ),
            ]
        );
        assert_eq!(runs[1].completed_at, None);
    }

    #[test]
    fn a_project_says_who_can_see_it() {
        let listing = r#"[
            {"id": "p1", "title": "App", "visibility": "workspace"},
            {"id": "p2", "title": "Infra", "visibility": "private"},
            {"id": "p3", "title": "Later", "visibility": "team"}
        ]"#;
        let visibility: Vec<Visibility> = parse_projects(listing)
            .unwrap()
            .into_iter()
            .map(|project| project.visibility)
            .collect();
        assert_eq!(
            visibility,
            [
                Visibility::Workspace,
                Visibility::Private,
                Visibility::Other("team".to_owned())
            ]
        );
    }

    #[test]
    fn a_doc_keeps_the_revision_a_write_must_name() {
        let doc = parse_doc(
            r##"{"id": "doc-1", "title": "Work in flight", "revision": 7, "content": "# Work"}"##,
        )
        .unwrap();
        assert_eq!(
            (doc.id.as_ref(), doc.revision, doc.content.as_str()),
            ("doc-1", 7, "# Work")
        );
    }

    #[test]
    fn titles_are_the_same_as_multica_tells_them_apart_for_a_duplicate() {
        assert!(same_title("Sign-in form", "  sign-IN\t form "));
        assert!(same_title("로그인 화면", "로그인  화면"));
        assert!(!same_title("Sign-in form", "Sign-in-form"));
        assert!(!same_title("Sign-in", "Sign-in form"));
    }

    #[test]
    fn a_comment_longer_than_multica_takes_is_not_sent() {
        let multica = Multica::new("/nonexistent/multica");
        let issue = IssueId::from("issue-1");
        let longest = "가".repeat(COMMENT_MAX_CHARS);
        assert!(
            matches!(
                multica.comment(&issue, None, &longest),
                Err(MulticaError::Spawn { .. })
            ),
            "a comment of the longest length Multica takes is sent"
        );
        let longer = format!("{longest}.");
        assert!(matches!(
            multica.comment(&issue, None, &longer),
            Err(MulticaError::CommentTooLong { chars }) if chars == COMMENT_MAX_CHARS + 1
        ));
        assert!(matches!(
            multica.comment_once(&issue, None, &longer, "key"),
            Err(MulticaError::CommentTooLong { .. })
        ));
    }
}
