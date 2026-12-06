use std::cell::RefCell;
use std::collections::{BTreeSet, HashSet};
use std::fmt::Write as _;
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::num::NonZeroU32;

use schemars::JsonSchema;
use serde::Deserialize;
use steprail_contract::{
    ApprovalTrailers, Approver, ApprovingMember, ChangedSources, CheckWhen, ContractError,
    PicturesCommand, PlanRevisionTrailers, RepoContract, StepTrailers,
};
use steprail_multica::{
    Actor, Assignee, COMMENT_MAX_CHARS, Comment, CommentId, Issue, IssueKey, Multica, MulticaError,
    Named, NewAssignee, NewIssue, RepositoryIdentity, RunContext, RunId, RunStart, StatusKey,
    TimelineEntry,
};
use tempfile::TempDir;

use crate::agent_cli::AgentCli;
use crate::approval::{self, Approved, Unapproved};
use crate::base_branch::{BaseBranch, BaseBranchError};
use crate::base_commit::{Base, BaseError};
use crate::checks::{self, Checked, Failure};
use crate::git::{CommitSha, Git, GitError, LoggedCommit};
use crate::host_command::{self, HostCommandError};
use crate::issue_branch::{self, BranchError, Followed};
use crate::issue_comment;
use crate::issue_status::{self, Keep};
use crate::new_comments::{self, Heard, ReadError};
use crate::pictures::{self, PictureComparison, Side, Unpictured};
use crate::plan_revision::{
    self, Draft, NeededApproval, PlanError, PlanRevision, Related, Relation, Requirements, Sources,
};
use crate::planned_scopes::{self, DeclareError};
use crate::pull_request::{
    self, Held, PicturesAt, PlanState, PullRequestReport, Request, Reviewed, Unopened,
};
use crate::question::{self, AskError, Question};
use crate::requirement_sources::{self, Asked, Drift, Unread};
use crate::scope_notice::{self, Naming};
use crate::snapshot::{self, Published, Scope as SnapshotScope};
use crate::stacking::{self, Commits, Refused, Unstacked};
use crate::step_report::{self, Overlaps, Pictures, Plan, StepReport};
use crate::work_in_flight::workspace::{self, Scope};
use crate::work_in_flight::{self, GatherError, Plans, WorkInFlight};
use crate::writer::{Barred, BarredFrom, Writer};

/// What a run waiting for an approval does.
const RUN_WAITS: &str = " End this run once nothing else is left: after a member approves the plan, the next run continues on this branch.";

/// What finishes a step's push or report that did not go through.
const RESUME: &str = "\nOnce what failed is fixed, call finish_step again before changing any file: it pushes what the remote lacks and posts the step reports the issue lacks, and nothing twice.";

/// Why a step report posted by a later call than the one that committed the step has no pictures.
const LATE_PICTURES: &str =
    "단계를 커밋한 호출이 이 보고를 올리지 못해 나중에 올렸으므로, 사진을 찍지 않았습니다.";

/// How many of an issue's most recently active comment threads `open_issue` shows.
const RECENT_THREADS: NonZeroU32 = NonZeroU32::new(10).expect("ten is not zero");

/// The step tools' work in one checkout: linking the session to an issue and ending each step.
/// The issue is read from the branch or the run, and the last step from the trailers in `git log`;
/// which comments the checkout has read is kept in its git directory (`new_comments`).
#[derive(Debug)]
pub(crate) struct StepTools {
    git: Git,
    multica: Multica,
    /// The run the tools serve, or `None` in a local session.
    run: Option<RunContext>,
    /// The questions the run asked on other issues, whose replies its step boundaries add.
    asked: RefCell<Vec<Question>>,
    /// The replies to those questions the run was shown.
    heard: RefCell<HashSet<String>>,
    /// What a step's checks passed on when new comments held the step back, for the call that
    /// commits it next.
    checked: RefCell<Option<CheckedFiles>>,
}

/// The files a step's checks passed on, as the tree a commit of them would record, from the base
/// commit whose contract declared the checks, with the checks that passed.
#[derive(Debug)]
struct CheckedFiles {
    tree: String,
    base: CommitSha,
    passed: Vec<checks::Passed>,
}

/// Why the `steprail.toml` a step would commit or hand over for review cannot be read. Once on the
/// base branch, such a contract would stop every step and run there.
#[derive(Debug, thiserror::Error)]
pub(crate) enum UnreadableContract {
    /// A symbolic link or anything else git would not commit as the file's text.
    #[error(
        "`{file}` in this checkout is not a regular file, so git would commit something other than the text the step tools read. {stakes}",
        file = RepoContract::FILE,
        stakes = stakes()
    )]
    NotRegular,
    #[error("`{file}` in this checkout cannot be read: {0}. {stakes}", file = RepoContract::FILE, stakes = stakes())]
    File(io::Error),
    #[error("`{file}` on this branch cannot be read: {0}. {stakes}", file = RepoContract::FILE, stakes = stakes())]
    Git(GitError),
    #[error("`{file}` cannot be read: {}", told(.0), file = RepoContract::FILE)]
    Contract(ContractError),
}

/// What an unreadable contract would do on the base branch, and where its format is.
fn stakes() -> String {
    format!(
        "On the base branch it would stop every step and every Multica run, so fix it first. Its format is the resource {}.",
        crate::mcp::contract_resource(&RepoContract::schema_file())
    )
}

/// A contract's parse error, with what it would do on the base branch. A contract of a version
/// this Steprail does not read may be one a newer Steprail reads, so the error alone says what to do.
fn told(source: &ContractError) -> String {
    match source {
        ContractError::UnsupportedVersion { .. } => source.to_string(),
        _ => format!("{source}\n{}", stakes()),
    }
}

/// Reads the `steprail.toml` a step commits, as the step tools will read it from the base branch.
/// Git commits a symbolic link as the path it names, so only a regular file is read. A checkout
/// without one has no contract, which is readable.
fn read_checkout_contract(git: &Git) -> Result<(), UnreadableContract> {
    let path = git.root().join(RepoContract::FILE);
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => return Err(UnreadableContract::NotRegular),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(UnreadableContract::File(error)),
    }
    let text = std::fs::read_to_string(&path).map_err(UnreadableContract::File)?;
    RepoContract::parse(&text)
        .map(drop)
        .map_err(UnreadableContract::Contract)
}

/// Reads the `steprail.toml` of the commit `head`, which a pull request hands over, as the step
/// tools will read it from the base branch.
fn read_branch_contract(git: &Git, head: &CommitSha) -> Result<(), UnreadableContract> {
    match git
        .file_at(head, RepoContract::FILE)
        .map_err(UnreadableContract::Git)?
    {
        None => Ok(()),
        Some(text) => RepoContract::parse(&text)
            .map(drop)
            .map_err(UnreadableContract::Contract),
    }
}

/// Why a step tool did not do what it was asked, told to the agent.
#[derive(Debug, thiserror::Error)]
pub(crate) enum StepError {
    #[error(
        "this session is not linked to an issue, since no issue records the branch the checkout is on, or several finished issues alone do: call open_issue with the issue's key, or create_issue for new work"
    )]
    NotLinked,
    #[error(
        "a Multica run works on the branch its issue records, which the wrapper moved the checkout to; `branch` is for local sessions"
    )]
    BranchInRun,
    #[error(
        "`branch` names the branch of the issue `key` names; give the key with it, or leave both out to read the linked issue"
    )]
    BranchWithoutKey,
    #[error(
        "{key} records no branch, so this Multica run cannot tell where its steps go; the wrapper records it when the run starts, so end this run and let the next start again"
    )]
    NoRecordedBranch { key: IssueKey },
    #[error("this Multica run has no issue, so there is no issue to link or report to")]
    RunWithoutIssue,
    #[error(
        "a Multica run works on the issue it was started for; create_issue is for local sessions"
    )]
    CreateInRun,
    #[error("this Multica run works on {run_issue}, not on {asked}")]
    OtherIssueInRun {
        run_issue: IssueKey,
        asked: IssueKey,
    },
    #[error("{}", BarredFrom { key, barred, named: named.as_deref(), in_run: *in_run })]
    NotWriter {
        key: IssueKey,
        barred: Barred,
        named: Option<String>,
        in_run: bool,
    },
    #[error("the step title is blank or spans lines; it becomes the commit subject")]
    Title,
    #[error(
        "the step's title and summary are {chars} characters long, but its step report holds at most {most} of them; shorten the summary"
    )]
    Summary { chars: usize, most: usize },
    #[error("the trailer `{key}` cannot be written: {reason}. Nothing was committed")]
    Trailer { key: String, reason: &'static str },
    #[error(
        "no file changed since the last commit, and the remote holds every step commit and the issue its step report, so there is nothing to commit, push or report"
    )]
    NothingChanged,
    #[error(
        "another session's step tools are working in this checkout; wait for that call to end, or work in a checkout of your own"
    )]
    CheckoutBusy,
    #[error("cannot hold this checkout for the call: {0}")]
    Hold(io::Error),
    #[error(
        "the checks passed, but {what} changed while they ran, so nothing was committed; call finish_step again to check what is there now"
    )]
    ChangedDuringChecks { what: &'static str },
    #[error("Nothing was committed: {0}")]
    CheckFailed(Box<Failure>),
    #[error(
        "{key} has new comments this checkout has not read, so {tool} wrote nothing: they follow. Read them, tell the person what they change, and call {tool} again when its work still stands{}", if *checks_kept { "; while the files stay as they are, the checks that passed do not run again" } else { "" }
    )]
    NewCommentsFirst {
        key: IssueKey,
        tool: &'static str,
        checks_kept: bool,
    },
    #[error("Nothing was committed: {0}")]
    SourcesChanged(Drift),
    #[error("No pull request was opened or updated: {0}")]
    PullRequestSourcesChanged(Drift),
    #[error(
        "No pull request was opened or updated: the issue's plan revisions could not be read to compare the requirement sources with: {0}"
    )]
    PullRequestSourcesUncompared(String),
    #[error(transparent)]
    Sources(#[from] Unread),
    #[error("No pull request was opened or updated: {0}")]
    PullRequestCheckFailed(Box<Failure>),
    #[error("Nothing was committed: {0}")]
    ContractRefused(UnreadableContract),
    #[error("No pull request was opened or updated: {0}")]
    PullRequestContractRefused(UnreadableContract),
    #[error("the pull request title is blank or spans lines")]
    PullRequestTitle,
    #[error(
        "this repository's contract declares no `[pull_request]` command, so the step tools open no pull request; tell the person the work on `{branch}` is ready for review"
    )]
    NoPullRequestCommand { branch: String },
    #[error(
        "files changed since the last commit; end the step with finish_step first, so the pull request holds them"
    )]
    UncommittedChanges,
    #[error("`{branch}` has no commit since the base commit, so there is nothing to review")]
    NothingToReview { branch: String },
    #[error(
        "the checks passed, but `{branch}` could not be pushed, so no pull request was opened or updated: {cause}"
    )]
    PushRefused { branch: String, cause: GitError },
    #[error(
        "`{branch}` on the remote held {}, which this checkout lacked. This checkout's unpushed commits follow them now, and this step's changes are left uncommitted on top, so nothing was committed, pushed or reported: read what those commits changed, then call finish_step again, which checks the combined work",
        Commits(received)
    )]
    StackedStep {
        branch: String,
        received: Vec<LoggedCommit>,
    },
    #[error(
        "`{branch}` on the remote held {}, which this checkout lacked. This checkout's unpushed commits follow them now, so nothing was pushed and no pull request was opened or updated: call open_pull_request again, which checks the combined work",
        Commits(received)
    )]
    StackedReview {
        branch: String,
        received: Vec<LoggedCommit>,
    },
    #[error(
        "`{branch}` on the remote held {}, which this checkout lacked. This checkout's unpushed commits follow them now, but the combined work fails the checks, so nothing was pushed: {failure}\nFix what fails and end the step with finish_step, which pushes them with it",
        Commits(received)
    )]
    StackedCheckFailed {
        branch: String,
        received: Vec<LoggedCommit>,
        failure: Box<Failure>,
    },
    #[error("{0}")]
    NotStacked(Box<Unstacked>),
    #[error(transparent)]
    PullRequest(#[from] Unopened),
    #[error("cannot run the checks: {0}")]
    Checks(io::Error),
    #[error(
        "the checks passed, but the commit was refused, by the repository's hooks or by git; fix what it says and call finish_step again:\n{0}"
    )]
    CommitRefused(GitError),
    #[error(
        "created {key}, but could not move to its branch: {cause}\ncall open_issue with {key} once that is fixed"
    )]
    BranchNotMade { key: IssueKey, cause: BranchError },
    #[error(
        "Multica gave no issue titled \"{title}\": {cause}\nWhile an unfinished issue of the project has that title, Multica creates no other and names that one: call open_issue with its key if it is this work, or create_issue with another title"
    )]
    NotCreated { title: String, cause: MulticaError },
    #[error(
        "the checkout is on `{branch}` for {key}, but the issue could not record it: {cause}\ncall open_issue with {key} and the branch `{branch}` once that is fixed"
    )]
    BranchNotRecorded {
        key: IssueKey,
        branch: String,
        cause: MulticaError,
    },
    #[error(
        "the plan, the issues it relates to, the description it answers and the requirement sources, if the repository declares them, are those of plan revision {number}; post a plan revision when one of them changes"
    )]
    PlanUnchanged { number: u32 },
    #[error(transparent)]
    PlannedScopes(#[from] DeclareError),
    #[error(transparent)]
    HostCommand(#[from] HostCommandError),
    #[error("{key} cannot commit a step yet: {reason}.{}", if *in_run { RUN_WAITS } else { "" })]
    NotApproved {
        key: IssueKey,
        reason: Unapproved,
        in_run: bool,
    },
    #[error("a plan cannot relate its issue {key} to itself")]
    RelatedToItself { key: IssueKey },
    #[error("the plan names {key} twice; name each related issue once, with one relation")]
    RelatedTwice { key: IssueKey },
    #[error(
        "`projects` names the projects of `scope: workspace`; the project scope is the linked issue's project"
    )]
    ProjectsOutsideWorkspace,
    #[error(transparent)]
    Plan(#[from] PlanError),
    #[error("cannot gather the work in flight: {0}")]
    InFlight(GatherError),
    #[error(transparent)]
    Branch(#[from] BranchError),
    #[error(transparent)]
    BaseBranch(#[from] BaseBranchError),
    #[error(transparent)]
    Base(#[from] BaseError),
    #[error(transparent)]
    Git(#[from] GitError),
    #[error(transparent)]
    Ask(#[from] AskError),
    #[error(transparent)]
    NewComments(#[from] ReadError),
    #[error(transparent)]
    Multica(#[from] MulticaError),
}

impl From<GatherError> for StepError {
    fn from(error: GatherError) -> Self {
        Self::InFlight(error)
    }
}

/// The issue a session is linked to, and where a step report on it goes.
struct Linked {
    issue: Issue,
    /// The issue's branch: the branch a local session is on, and the one a run's own branch
    /// follows, since the daemon's runs share one repository, where git checks a branch out in one
    /// worktree only.
    branch: String,
    run: Option<RunId>,
    /// The comment a run must answer under, when a comment started it.
    reply_to: Option<CommentId>,
}

/// Another issue a plan relates to, as the agent names it.
#[derive(Debug, Deserialize, JsonSchema)]
pub(crate) struct Relating {
    /// The other issue's key, such as `APP-7`.
    pub(crate) issue: String,
    /// `depends_on` when this work can go on only after that issue is finished: the step tools
    /// make this issue wait on it. `conflicts_with` when the two plans or their changes may not
    /// fit together: the step tools tell that issue. `duplicates` when this work may be the same
    /// as that issue's, which came first: the step tools tell that issue, and people decide
    /// whether to close this one as its duplicate.
    pub(crate) relation: Relation,
    /// Why, for the people reading both issues: what this plan needs from it, where the two
    /// meet, or what makes them the same work.
    pub(crate) note: String,
}

/// A trailer the repository's commit conventions require, as the agent names it.
#[derive(Debug, Deserialize, JsonSchema)]
pub(crate) struct RepositoryTrailer {
    /// The trailer's key, such as `Signed-off-by` or `Co-authored-by`: letters, digits and `-`,
    /// starting with a letter or a digit. Keys beginning with `Steprail-` are the step tools' own.
    pub(crate) key: String,
    /// Its value, on one line.
    pub(crate) value: String,
}

impl RepositoryTrailer {
    /// The `Key: value` line git reads as this trailer in a message's last paragraph.
    fn line(&self) -> Result<String, StepError> {
        let refused = |reason| StepError::Trailer {
            key: self.key.clone(),
            reason,
        };
        let key = self.key.as_str();
        let shaped = key
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_alphanumeric())
            && key
                .chars()
                .all(|character| character.is_ascii_alphanumeric() || character == '-');
        if !shaped {
            return Err(refused(
                "a key is letters, digits and `-`, starting with a letter or a digit",
            ));
        }
        if key.to_ascii_lowercase().starts_with("steprail-") {
            return Err(refused(
                "keys beginning with `Steprail-` are the step tools' own",
            ));
        }
        let value = self.value.trim();
        if value.is_empty() || value.contains(['\n', '\r']) {
            return Err(refused("a value is one line that is not blank"));
        }
        Ok(format!("{key}: {value}"))
    }
}

/// Whose unfinished work `list_work_in_flight` lists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum InFlightScope {
    /// The other unfinished issues of the linked issue's project, with the paths their branches
    /// changed.
    #[default]
    Project,
    /// The unfinished issues of the workspace, or of the projects named, without paths.
    Workspace,
}

/// The issue's plan revisions as `open_issue` shows them.
enum Planned {
    Read {
        revisions: Vec<PlanRevision>,
        approval: ApprovalState,
    },
    Unreadable(PlanError),
}

/// Whether the latest plan revision is approved, as `open_issue` shows it.
enum ApprovalState {
    NotRequired,
    Judged(Result<Approved, Unapproved>),
    /// The contract or Multica could not be read to judge it.
    Unknown(String),
}

impl StepTools {
    pub(crate) fn new(git: Git, multica: Multica, run: Option<RunContext>) -> Self {
        Self {
            git,
            multica,
            run,
            asked: RefCell::default(),
            heard: RefCell::default(),
            checked: RefCell::default(),
        }
    }

    /// Creates an issue and links the session to it on its branch, `branch` or else the issue
    /// key's, which the issue records. A branch named here is checked before the issue is created,
    /// so a refused one leaves no issue behind.
    pub(crate) fn create_issue(
        &self,
        title: &str,
        description: &str,
        project: &str,
        branch: Option<&str>,
    ) -> Result<String, StepError> {
        let _held = self.hold_checkout()?;
        if self.run.is_some() {
            return Err(StepError::CreateInRun);
        }
        let project = self.multica.project(project)?;
        let base_branch = BaseBranch::of_project(&self.multica, &self.git, Some(&project.id))?;
        let repository = self.git.repository()?;
        let catalog = self.multica.status_catalog()?;
        if let Some(branch) = branch {
            issue_branch::claim(
                &self.multica,
                &catalog,
                None,
                branch,
                base_branch.name(),
                &repository,
            )?;
        }
        let person = self.multica.signed_in_user()?;
        let issue = self
            .multica
            .create_issue(&NewIssue {
                title,
                description,
                project: project.id.as_ref(),
                parent: None,
                assignee: Some(NewAssignee::Member(&person.id)),
                status: None,
                on_pull_request_merge: None,
            })
            .map_err(|cause| StepError::NotCreated {
                title: title.to_owned(),
                cause,
            })?;
        let not_made = |cause| StepError::BranchNotMade {
            key: issue.key.clone(),
            cause,
        };
        let branch = if let Some(branch) = branch {
            branch.to_owned()
        } else {
            let branch = issue_branch::default_name(&issue.key);
            issue_branch::claim(
                &self.multica,
                &catalog,
                Some(&issue.id),
                &branch,
                base_branch.name(),
                &repository,
            )
            .map_err(not_made)?;
            branch
        };
        let followed = issue_branch::follow(&self.git, &branch).map_err(not_made)?;
        self.record_branch(&issue, &branch, &repository)
            .map_err(|error| match error {
                StepError::Branch(refused) => not_made(refused),
                other => other,
            })?;
        Ok(format!(
            "Created {key} ({id}), assigned it to you and linked this session to it on the branch `{branch}`, {how}, which the issue now records. \
             Uncommitted changes came along. {base} End each step with finish_step.",
            key = issue.key,
            id = issue.id,
            how = followed.how(),
            base = base_branch.describe(),
        ))
    }

    /// Records `branch` in `repository` as `issue`'s, once the checkout is on it, as far as the
    /// issue does not record them yet. An issue that claimed the branch at the same moment as
    /// another, with a lower number, is refused it.
    fn record_branch(
        &self,
        issue: &Issue,
        branch: &str,
        repository: &RepositoryIdentity,
    ) -> Result<(), StepError> {
        issue_branch::record(&self.multica, issue, branch, repository).map_err(
            |error| match error {
                BranchError::Multica(cause) => StepError::BranchNotRecorded {
                    key: issue.key.clone(),
                    branch: branch.to_owned(),
                    cause,
                },
                refused => StepError::Branch(refused),
            },
        )
    }

    /// The branch `issue` works on in `repository`: the one it records, or else `asked` or the
    /// issue key's, checked before the issue records it.
    fn branch_of(
        &self,
        issue: &Issue,
        asked: Option<&str>,
        repository: &RepositoryIdentity,
    ) -> Result<String, StepError> {
        issue_branch::in_repository(issue, repository)?;
        match (issue_branch::recorded(issue)?, asked) {
            (Some(recorded), Some(asked)) if recorded != asked => {
                Err(StepError::Branch(BranchError::Differs {
                    key: issue.key.clone(),
                    recorded: recorded.to_owned(),
                }))
            }
            (Some(recorded), _) => {
                let unfinished = self.multica.status_catalog()?.unfinished();
                let recording = issue_branch::recording(&self.multica, repository, &unfinished)?;
                issue_branch::sole(issue, recorded, &recording)?;
                Ok(recorded.to_owned())
            }
            (None, asked) => {
                let branch =
                    asked.map_or_else(|| issue_branch::default_name(&issue.key), str::to_owned);
                let base_branch = BaseBranch::of_issue(&self.multica, &self.git, issue)?;
                issue_branch::claim(
                    &self.multica,
                    &self.multica.status_catalog()?,
                    Some(&issue.id),
                    &branch,
                    base_branch.name(),
                    repository,
                )?;
                Ok(branch)
            }
        }
    }

    /// Reads an issue with its recent comments and links the session to it, on `branch` when the
    /// issue records none yet. A local session is also shown the issue's new comments, as a step
    /// boundary reads them, and marks read those and no other: a comment written after they were
    /// read stays new.
    pub(crate) fn open_issue(
        &self,
        key: Option<&str>,
        branch: Option<&str>,
    ) -> Result<String, StepError> {
        let _held = self.hold_checkout()?;
        if branch.is_some() {
            if self.run.is_some() {
                return Err(StepError::BranchInRun);
            }
            if key.is_none() {
                return Err(StepError::BranchWithoutKey);
            }
        }
        let (issue, branch, followed) = match (&self.run, key) {
            (Some(_), key) => {
                let linked = self.linked()?;
                if let Some(key) = key {
                    let asked = self.multica.issue(key)?;
                    if asked.id != linked.issue.id {
                        return Err(StepError::OtherIssueInRun {
                            run_issue: linked.issue.key,
                            asked: asked.key,
                        });
                    }
                }
                (linked.issue, linked.branch, Followed::InRun)
            }
            (None, None) => {
                let linked = self.linked()?;
                (linked.issue, linked.branch, Followed::Stayed)
            }
            (None, Some(key)) => {
                let issue = self.multica.issue(key)?;
                let repository = self.git.repository()?;
                let branch = self.branch_of(&issue, branch, &repository)?;
                let followed = issue_branch::follow(&self.git, &branch)?;
                self.record_branch(&issue, &branch, &repository)?;
                (issue, branch, followed)
            }
        };
        let unread = match self.run {
            Some(_) => None,
            None => Some(new_comments::read_new(
                &self.git,
                &self.multica,
                &issue,
                &new_comments::Listing::default(),
            )),
        };
        let heard = match &unread {
            Some(Ok(unread)) => unread.heard(),
            Some(Err(_)) | None => &[],
        };
        let comments: Vec<Comment> = self
            .multica
            .recent_comments(&issue.id, RECENT_THREADS)?
            .into_iter()
            .filter(|comment| !heard.iter().any(|heard| heard.comment.id == comment.id))
            .collect();
        let timeline = self.multica.timeline(&issue.id)?;
        let base_branch = BaseBranch::of_issue(&self.multica, &self.git, &issue);
        let base = match &base_branch {
            Ok(branch) => Base::read(&self.git, branch.clone()).map_err(|error| error.to_string()),
            Err(error) => Err(error.to_string()),
        };
        let plan = match plan_revision::revisions(&timeline) {
            Ok(revisions) => Planned::Read {
                approval: self.approval_state(&base, &timeline, &revisions, &issue, &branch),
                revisions,
            },
            Err(error) => Planned::Unreadable(error),
        };
        let parent = issue
            .parent
            .as_ref()
            .map(|parent| self.multica.issue(parent.as_ref()))
            .transpose()?;
        let described = describe(
            &issue,
            parent.as_ref(),
            &branch,
            &followed,
            base_branch.as_ref(),
            &plan,
            &comments,
        );
        let described = described + &self.writer_note(&issue);
        Ok(match unread {
            None => described,
            Some(unread) => described + &shown_and_marked_read(&issue.key, unread),
        })
    }

    /// The unfinished work `scope` asks for: beside the linked issue in its project, or across the
    /// workspace, limited to the projects `projects` names when it names any.
    pub(crate) fn work_in_flight(
        &self,
        scope: InFlightScope,
        projects: &[String],
    ) -> Result<String, StepError> {
        match scope {
            InFlightScope::Project if projects.is_empty() => self.project_work(),
            InFlightScope::Project => Err(StepError::ProjectsOutsideWorkspace),
            InFlightScope::Workspace => {
                let scope = Scope::named(&self.multica, projects)?;
                Ok(workspace::gather(&self.multica, scope)?.describe())
            }
        }
    }

    /// The other unfinished issues of the linked issue's project and of any project recording the
    /// checkout's repository, with their plans and what their branches changed, then the other
    /// unfinished issues that a blocker ties to it, with their plans.
    fn project_work(&self) -> Result<String, StepError> {
        let linked = self.linked()?;
        let base = self.base(&linked.issue)?;
        let gathered = work_in_flight::gather(
            &self.multica,
            &self.git,
            &linked.issue,
            &base,
            Plans::Read,
            jiff::Timestamp::now(),
        )?;
        let tied = work_in_flight::tied(&self.multica, &linked.issue, &gathered);
        let mut text = gathered.describe();
        text.push('\n');
        text.push_str(&tied.describe());
        Ok(text)
    }

    /// Runs `tool`, which reports the issue's work at a step boundary or refuses, and in a local
    /// session adds to what it says, done (`Ok`) or refused (`Err`), the issue's new comments: those
    /// the checkout has not read and the replies to the questions the issue asked, other than
    /// reports of the work and records of the questions. A checkout that never read the issue
    /// starts after its latest report as it stood before `tool` ran. A run gets the comments of its
    /// issue as Multica delivers them, under Multica's rules on who may direct its agent, and its
    /// step boundaries add the replies to the questions it asked, which Multica does not deliver.
    pub(crate) fn at_step_boundary(
        &self,
        tool: impl FnOnce(&Self) -> Result<String, StepError>,
    ) -> Result<String, String> {
        let reading = match self.run {
            Some(_) => None,
            None => match self.linked() {
                Err(StepError::NotLinked) => None,
                linked => Some(linked.and_then(|linked| {
                    new_comments::ensure(&self.git, &self.multica, &linked.issue)?;
                    Ok(linked.issue)
                })),
            },
        };
        let said = tool(self).map_err(|error| error.to_string());
        let heard = match reading {
            None if self.run.is_some() => self.run_answers(),
            None => String::new(),
            Some(reading) => match reading.and_then(|issue| {
                Ok(describe_new_comments(
                    &issue.key,
                    &new_comments::read_new(
                        &self.git,
                        &self.multica,
                        &issue,
                        &new_comments::Listing::default(),
                    )?
                    .mark_read()?,
                ))
            }) {
                Ok(text) => text,
                Err(error) => format!("\n\nThe issue's new comments could not be read: {error}"),
            },
        };
        match said {
            Ok(text) => Ok(text + &heard),
            Err(text) => Err(text + &heard),
        }
    }

    /// The replies to the questions the run asked that it has not been shown, as a step boundary
    /// adds them.
    fn run_answers(&self) -> String {
        let asked = self.asked.borrow();
        if asked.is_empty() {
            return String::new();
        }
        match new_comments::answers(&self.multica, &asked, &mut self.heard.borrow_mut()) {
            Ok(answers) if answers.is_empty() => String::new(),
            Ok(answers) => {
                let mut text = "\n\nNew replies to the questions this run asked, oldest first. Tell what they say in the plan or the work they bear on.\n".to_owned();
                new_comments::describe_heard(&mut text, &answers);
                text
            }
            Err(error) => {
                format!(
                    "\n\nThe replies to the questions this run asked could not be read: {error}"
                )
            }
        }
    }

    /// Asks the issue `key` `content` from the linked issue: posts the question on it, asking for
    /// answers in its thread, and records it on the linked issue, whose new comments then hold the
    /// answers.
    pub(crate) fn ask_issue(&self, key: &str, content: &str) -> Result<String, StepError> {
        let linked = self.linked()?;
        let asked = self.multica.issue(key)?;
        let question = question::ask(
            &self.multica,
            &linked.issue,
            linked.reply_to.as_ref(),
            &asked,
            content,
        )?;
        let reading = if self.run.is_some() {
            let mut questions = self.asked.borrow_mut();
            if !questions.contains(&question) {
                questions.push(question.clone());
            }
            "this run's step boundaries add the replies to what they say"
        } else {
            "post_plan, finish_step, open_pull_request and `steprail new-comments` show the replies as new comments"
        };
        Ok(format!(
            "Asked {} in comment {} and recorded the question on {}. Answers come as replies in that comment's thread; {reading}.",
            question.key, question.comment, linked.issue.key
        ))
    }

    /// Posts `plan` as the issue's next plan revision, with what changed from the latest one and
    /// the issues it relates to, records the relations that are new in Multica, and moves the
    /// issue to backlog when the repository's contract wants plan revisions approved. `scopes`,
    /// when given, become the issue's planned scopes, held to the rules a printed scope is held to
    /// before anything is written; the plan posted again with other scopes declares them alone.
    pub(crate) fn post_plan(
        &self,
        plan: &str,
        relating: &[Relating],
        scopes: Option<&[String]>,
    ) -> Result<String, StepError> {
        let plan = plan_revision::plan_text(plan)?;
        let _held = self.hold_checkout()?;
        let linked = self.linked()?;
        self.ensure_writer(&linked.issue)?;
        let related = self.resolve(&linked.issue, relating)?;
        let base = self.base(&linked.issue)?;
        let planned = scopes
            .map(|names| {
                let command = base
                    .contract
                    .as_ref()
                    .and_then(|contract| contract.scopes.as_ref());
                planned_scopes::scopes_of(names, command)
            })
            .transpose()?;
        let approved_by = base
            .contract
            .as_ref()
            .and_then(|contract| contract.approval.plan);
        let timeline = self.multica.timeline(&linked.issue.id)?;
        let revisions = plan_revision::revisions(&timeline)?;
        let previous = revisions.last();
        let requirements = Requirements::of(&linked.issue.description);
        let sources = self.sources(&base, &linked.issue, &linked.branch)?;
        self.ensure_comments_read(&linked.issue, "post_plan")?;
        if let Some(previous) = previous.filter(|previous| {
            previous.repeated_by(&requirements, sources.as_ref(), plan, &related)
        }) {
            let before = revisions.iter().rev().nth(1);
            let resumed = self.resume_plan(
                &linked.issue,
                &timeline,
                previous,
                before,
                &related,
                approved_by.is_some(),
            );
            let Some(planned) = planned else {
                return resumed;
            };
            return match resumed {
                Ok(told) => Ok(told + &self.declare_planned(&linked.issue, planned)?.1),
                Err(StepError::PlanUnchanged { number }) => {
                    match self.declare_planned(&linked.issue, planned)? {
                        (true, declared) => Ok(format!(
                            "Plan revision {number} on {} already holds this plan.{declared}",
                            linked.issue.key
                        )),
                        (false, _) => Err(StepError::PlanUnchanged { number }),
                    }
                }
                Err(error) => Err(error),
            };
        }
        let number = plan_revision::next_number(&revisions);
        let approval = approved_by.map(|approver| NeededApproval {
            approver,
            note: match &self.run {
                Some(_) => {
                    "워크스페이스의 member가 이 이슈를 backlog에서 끝나지 않은 status로 옮기면 승인됩니다. 옮긴 사람이 이슈를 맡은 에이전트를 호출할 수 있으면, 에이전트가 그 이동으로 깨어나 이 플랜대로 일을 잇습니다."
                }
                None => {
                    "이 플랜을 올린 사람이 아닌 워크스페이스의 member가 이 이슈를 backlog에서 끝나지 않은 status로 옮기면 승인됩니다."
                }
            },
        });
        let content = plan_revision::render(
            &Draft {
                key: &linked.issue.key,
                number,
                requirements: &requirements,
                sources: sources.as_ref(),
                plan,
                related: &related,
                approval,
            },
            previous,
        );
        self.multica
            .comment(&linked.issue.id, linked.reply_to.as_ref(), &content)?;
        let mut told = format!("Posted plan revision {number} on {}.", linked.issue.key);
        told.push_str(&self.record_relations(&linked.issue, number, &related, previous));
        match approved_by {
            None => {
                told.push_str(" This repository needs no approval of its plans; post the plan again whenever it changes.");
                told.push_str(&self.keep_status(&linked.issue, &StatusKey::in_progress()));
            }
            Some(_) => told.push_str(&self.park(&linked.issue)),
        }
        if let Some(planned) = planned {
            told.push_str(&self.declare_planned(&linked.issue, planned)?.1);
        }
        Ok(told)
    }

    /// Declares `scopes` as `issue`'s planned scopes: whether that changed them, and what it did
    /// as sentences after a plan's, with the other unfinished issues that name the same scopes.
    fn declare_planned(
        &self,
        issue: &Issue,
        scopes: BTreeSet<SnapshotScope>,
    ) -> Result<(bool, String), StepError> {
        let now = jiff::Timestamp::now();
        let declared = planned_scopes::declare(&self.multica, issue, scopes, now)?;
        let mut told = match (declared.changed, declared.scopes.is_empty()) {
            (true, false) => format!(
                " Declared the planned scopes {}.",
                snapshot::quoted(declared.scopes.keys().map(SnapshotScope::as_str))
            ),
            (true, true) => " Removed the planned scopes.".to_owned(),
            (false, _) => " The planned scopes are unchanged.".to_owned(),
        };
        if declared.scopes.is_empty() {
            return Ok((declared.changed, told));
        }
        let current = match Published::of(issue, now) {
            Published::Current(snapshot) => Some(snapshot),
            Published::None | Published::Stale(_) | Published::Unreadable(_) => None,
        };
        let ours = scope_notice::named(current.as_ref(), Some(&declared.scopes));
        let sharing: Vec<String> = work_in_flight::beside(
            &self.multica,
            issue,
            &self.git.repository()?,
            &self.multica.status_catalog()?,
        )?
        .iter()
        .filter(|other| work_in_flight::compared(issue, other))
        .filter_map(|other| {
            let theirs = match Published::of(other, now) {
                Published::Current(snapshot) => Some(snapshot),
                Published::None | Published::Stale(_) | Published::Unreadable(_) => None,
            };
            let theirs =
                scope_notice::named(theirs.as_ref(), planned_scopes::Planned::of(other).scopes());
            let shared = scope_notice::shared(&ours, &theirs);
            (!shared.is_empty()).then(|| {
                let scopes: Vec<String> = shared
                    .iter()
                    .map(|shared| match shared.there.how {
                        Naming::Changed => format!("`{}`", shared.scope),
                        Naming::Planned => {
                            format!("`{}` (planned there)", shared.scope)
                        }
                    })
                    .collect();
                format!("{}: {}", other.key, scopes.join(", "))
            })
        })
        .collect();
        if !sharing.is_empty() {
            let _ = write!(
                told,
                " Other unfinished issues name the same scopes: {}. Read their plans with list_work_in_flight, and name a relation in the plan when the work must be ordered.",
                sharing.join("; ")
            );
        }
        Ok((declared.changed, told))
    }

    /// The issues `relating` names, read from Multica, refused when one is the issue itself or
    /// named twice.
    fn resolve(&self, issue: &Issue, relating: &[Relating]) -> Result<Vec<Related>, StepError> {
        let mut related: Vec<Related> = Vec::new();
        for relating in relating {
            let other = self.multica.issue(relating.issue.trim())?;
            if other.id == issue.id {
                return Err(StepError::RelatedToItself { key: other.key });
            }
            if related.iter().any(|named| named.issue == other.id) {
                return Err(StepError::RelatedTwice { key: other.key });
            }
            related.push(Related {
                note: plan_revision::note_text(&relating.note)?,
                issue: other.id,
                key: other.key,
                relation: relating.relation,
            });
        }
        Ok(related)
    }

    /// Finishes what posting plan revision `latest` left, when the agent posts the same plan again:
    /// records each relation it was the first to name, against `before`, that Multica does not hold,
    /// and moves the issue to backlog when `needs_approval` and no member moved the issue since the
    /// revision was posted, since that move is theirs to make. Refused as unchanged when nothing was
    /// left.
    fn resume_plan(
        &self,
        issue: &Issue,
        timeline: &[TimelineEntry],
        latest: &PlanRevision,
        before: Option<&PlanRevision>,
        related: &[Related],
        needs_approval: bool,
    ) -> Result<String, StepError> {
        let mut unrecorded = Vec::new();
        for related in plan_revision::new_relations(related, before) {
            let recorded = match related.relation {
                Relation::DependsOn => issue
                    .blockers
                    .iter()
                    .any(|blocker| blocker.issue == related.issue),
                Relation::ConflictsWith | Relation::Duplicates => plan_revision::told(
                    &self.multica.timeline(&related.issue)?,
                    &issue.id,
                    latest.number,
                    related.relation,
                ),
            };
            if !recorded {
                unrecorded.push(related);
            }
        }
        let moved_by_member = timeline.iter().any(|entry| {
            matches!(entry, TimelineEntry::StatusChanged(change)
                if matches!(change.by, Actor::Member { .. }) && change.at > latest.comment.created_at)
        });
        let park = needs_approval && !issue.status.is_backlog() && !moved_by_member;
        if unrecorded.is_empty() && !park {
            return Err(StepError::PlanUnchanged {
                number: latest.number,
            });
        }
        let mut told = format!(
            "Plan revision {} on {} already holds this plan; finished what posting it left.",
            latest.number, issue.key
        );
        told.push_str(&self.record(issue, latest.number, unrecorded));
        if park {
            told.push_str(&self.park(issue));
        }
        Ok(told)
    }

    /// Records in Multica the relations plan revision `number` names that the revision before it
    /// did not, and says which dependencies it dropped.
    /// A dropped dependency's blocker stays, since a person may have made the same one by hand.
    fn record_relations(
        &self,
        issue: &Issue,
        number: u32,
        related: &[Related],
        previous: Option<&PlanRevision>,
    ) -> String {
        let mut told = self.record(
            issue,
            number,
            plan_revision::new_relations(related, previous),
        );
        for dropped in previous
            .into_iter()
            .flat_map(|previous| plan_revision::dropped_relations(related, previous))
            .filter(|dropped| dropped.relation == Relation::DependsOn)
        {
            let other = &dropped.key;
            let this = &issue.key;
            let _ = write!(
                told,
                " This revision no longer depends on {other}, but Multica keeps any blocker made for it; `multica issue update {this} --remove-blocked-by {other}` removes it."
            );
        }
        told
    }

    /// Records in Multica `relations`, which plan revision `number` of `issue` was the first to
    /// name: a dependency as a blocker of `issue`, a conflict or a duplicate as a comment on the
    /// other issue, ending with a marker by which a later call finds it. What could not be recorded
    /// is told, not refused, since the revision is already posted.
    fn record<'a>(
        &self,
        issue: &Issue,
        number: u32,
        relations: impl IntoIterator<Item = &'a Related>,
    ) -> String {
        let this = &issue.key;
        let mut told = String::new();
        for related in relations {
            let other = &related.key;
            let tell_other = |headline: &str| {
                let content = format!(
                    "{}[{this}](mention://issue/{})의 플랜 리비전 {number}에 적힌 까닭입니다.\n\n> {}\n\n{}",
                    issue_comment::opening(&issue_comment::note(headline), &[]),
                    issue.id,
                    related.note,
                    plan_revision::relation_marker(&issue.id, number, related.relation)
                );
                self.multica.comment(&related.issue, None, &content)
            };
            let _ = match related.relation {
                Relation::DependsOn => match self.multica.add_blocker(&issue.id, other) {
                    Ok(()) => write!(
                        told,
                        " Made {this} wait on {other}: Multica starts no run of {this} while {other} is unfinished.{}",
                        if self.run.is_some() {
                            " A later run continues on this branch; if nothing in the plan can go on before every issue it waits on is finished, end this run now."
                        } else {
                            ""
                        }
                    ),
                    Err(error) => write!(told, " Could not make {this} wait on {other}: {error}"),
                },
                Relation::ConflictsWith => match tell_other(&format!(
                    "{this}의 플랜이 이 이슈와 충돌할 수 있다고 적었습니다."
                )) {
                    Ok(_) => write!(
                        told,
                        " Told {other} on its issue that this plan may conflict with it."
                    ),
                    Err(error) => write!(told, " Could not tell {other} on its issue: {error}"),
                },
                Relation::Duplicates => {
                    let _ = write!(
                        told,
                        " This plan names {other} as possibly the same work. People decide whether it is: the plan revision tells them how to close {this} as its duplicate.{}",
                        if self.run.is_some() {
                            ""
                        } else {
                            " Ask the person whether to go on before the next step."
                        }
                    );
                    match tell_other(&format!(
                        "{this}의 플랜이 이 이슈와 같은 일일 수 있다고 적었습니다."
                    )) {
                        Ok(_) => write!(told, " Told {other} on its issue."),
                        Err(error) => write!(told, " Could not tell {other} on its issue: {error}"),
                    }
                }
            };
        }
        told
    }

    /// In a local session, keeps `issue` in `wanted` as [`issue_status::keep`] says, starting no
    /// run, and says what came of it; nothing when it is there already. A run's agent keeps its
    /// issue's status itself, as Multica's brief tells it. A move that fails leaves the call
    /// standing, since what it did is done: it is told instead.
    fn keep_status(&self, issue: &Issue, wanted: &StatusKey) -> String {
        if self.run.is_some() || issue.status == *wanted {
            return String::new();
        }
        self.move_status(issue, wanted)
            .unwrap_or_else(|error| format!(" Could not move {} to `{wanted}`: {error}", issue.key))
    }

    /// Reads what [`issue_status::keep`] needs of `issue` and does what it says.
    fn move_status(&self, issue: &Issue, wanted: &StatusKey) -> Result<String, MulticaError> {
        let catalog = self.multica.status_catalog()?;
        let follows_workflow = match &issue.project {
            Some(project) => self
                .multica
                .projects()?
                .iter()
                .any(|listed| listed.id == *project && listed.workflow.is_some()),
            None => false,
        };
        Ok(
            match issue_status::keep(&issue.status, wanted, &catalog, follows_workflow) {
                Keep::Already => String::new(),
                Keep::Left(left) => left.told(&issue.key),
                Keep::Move => {
                    self.multica
                        .set_status(&issue.id, wanted, RunStart::Suppressed)?;
                    format!(" Moved {} to `{wanted}`.", issue.key)
                }
            },
        )
    }

    /// Moves `issue` to backlog, where it awaits approval of its latest plan revision, and says
    /// what happens next.
    fn park(&self, issue: &Issue) -> String {
        let parked = if issue.status.is_backlog() {
            Ok(())
        } else {
            self.multica
                .set_status(&issue.id, &StatusKey::backlog(), RunStart::Allowed)
        };
        match parked {
            Ok(()) => format!(
                " The issue is in backlog, awaiting approval of this revision. {}",
                match &self.run {
                    Some(_) => {
                        "End this run now: no step commits until a member moves the issue out of backlog, and the run after that continues on this branch."
                    }
                    None => {
                        "No step commits until a member other than you moves it out of backlog; tell the person, so a teammate can review the plan on the issue."
                    }
                }
            ),
            Err(error) => format!(
                " It needs approval, but could not be moved to backlog: {error}\nUntil it is there, no move can approve the plan: a member must move it to backlog and then out of it."
            ),
        }
    }

    /// Ends a step: runs the checks, commits with the step tools' trailers and the repository's,
    /// pushes and reports on the issue, naming `agent_cli` as the agent CLI that ended it.
    /// Runs the host command `name` the contract at the base commit declares, at the checkout's root
    /// outside any sandbox, and tells how it ended with the end of its output. It commits nothing.
    pub(crate) fn run_host_command(&self, name: &str) -> Result<String, StepError> {
        let linked = self.linked()?;
        let base = self.base(&linked.issue)?;
        let declared = base
            .contract
            .as_ref()
            .map_or(&[][..], |contract| &contract.host_commands);
        Ok(host_command::run(self.git.root(), declared, name)?.to_string())
    }

    pub(crate) fn finish_step(
        &self,
        title: &str,
        summary: &str,
        repository_trailers: &[RepositoryTrailer],
        agent_cli: Option<&AgentCli>,
    ) -> Result<String, StepError> {
        let title = step_title(title, summary)?;
        let repository_lines = repository_trailers
            .iter()
            .map(RepositoryTrailer::line)
            .collect::<Result<Vec<_>, _>>()?;
        let _held = self.hold_checkout()?;
        let linked = self.linked()?;
        self.ensure_writer(&linked.issue)?;
        let branch = linked.branch.clone();
        let base = self.base(&linked.issue)?;
        if !self.git.has_changes()? {
            return self.resume_steps(&linked, &branch, &base, agent_cli);
        }
        read_checkout_contract(&self.git).map_err(StepError::ContractRefused)?;
        let outside_commits = outside_commits(
            &self.git.commits_since(&base.commit)?,
            linked.issue.id.as_ref(),
        );
        let timeline = self.multica.timeline(&linked.issue.id)?;
        let revisions = plan_revision::revisions(&timeline)?;
        let sources = self.sources(&base, &linked.issue, &linked.branch)?;
        let approved = self.approved(
            &base,
            &timeline,
            &revisions,
            &linked.issue,
            sources.as_ref(),
        )?;
        let drift = drift_of(
            &base,
            revisions.last(),
            sources.as_ref(),
            StepError::SourcesChanged,
        )?;
        let passed = self.check_step(
            &base,
            &linked.issue,
            &revisions,
            approved.as_ref(),
            sources.as_ref(),
        )?;

        let mut trailers = step_trailers(&linked, revisions.last(), approved.as_ref()).lines();
        trailers.extend(repository_lines);
        let message = match summary.trim() {
            "" => title.to_owned(),
            body => format!("{title}\n\n{body}"),
        };
        self.ensure_writer_still(&linked.issue)?;
        let commit = self
            .git
            .commit_all(&message, &trailers)
            .map_err(StepError::CommitRefused)?;
        let pushed = self.push_step(&branch, &commit)?;
        let pictured = base
            .contract
            .as_ref()
            .and_then(|contract| contract.evidence.pictures.as_ref())
            .map(|command| self.picture(&base, command));
        let in_flight = work_in_flight::gather(
            &self.multica,
            &self.git,
            &linked.issue,
            &base,
            Plans::Skipped,
            jiff::Timestamp::now(),
        );
        let report = StepReport {
            title,
            summary,
            commit: &commit,
            base: &base.commit,
            branch: &branch,
            plan: plan_line(revisions.last(), approved.as_ref()),
            checks: match base.contract {
                None => step_report::Checks::NoContract,
                Some(_) => step_report::Checks::Passed(&passed),
            },
            push: match pushed {
                Ok(()) => step_report::Push::Pushed,
                Err(_) => step_report::Push::Failed,
            },
            outside_commits: &outside_commits,
            pictures: pictured.as_ref().map(|pictured| match pictured {
                Ok((_, comparison)) => Pictures::Compared(comparison),
                Err(unpictured) => Pictures::Unpictured(unpictured.in_korean()),
            }),
            overlaps: Some(overlaps_of(&in_flight)),
            agent_cli,
            sources: drift,
        };
        let posted = self.post_report(&linked, &report, pictured.as_ref());
        Ok(tell_finished(
            &report,
            &pushed,
            &posted,
            pictured.as_ref(),
            in_flight.as_ref().err(),
            &linked.issue.key,
        ) + &self.keep_status(&linked.issue, &StatusKey::in_progress()))
    }

    /// Pushes `branch` up to `commit`, the step commit this call made: whether the push went
    /// through. When the remote holds commits this checkout lacks, the step is stacked on them and
    /// its commit undone, so the call that commits it again checks the combined work first.
    fn push_step(
        &self,
        branch: &str,
        commit: &CommitSha,
    ) -> Result<Result<(), GitError>, StepError> {
        let Err(refused) = self.git.push(branch) else {
            return Ok(Ok(()));
        };
        match stacking::after_refusal(
            &self.git,
            branch,
            Some(commit),
            self.run.is_some(),
            "finish_step",
        )? {
            Refused::Unexplained => Ok(Err(refused)),
            Refused::Stacked(received) => {
                self.git.uncommit_head()?;
                Err(StepError::StackedStep {
                    branch: branch.to_owned(),
                    received,
                })
            }
            Refused::Unstacked(unstacked) => Err(StepError::NotStacked(unstacked)),
        }
    }

    /// Finishes what earlier calls of `finish_step` left when no file changed since: pushes
    /// `branch` when the remote lacks its commits, and posts a step report of each step commit of
    /// the issue since the base commit that no step report on the issue names, oldest first. The
    /// remote and the issue are the record, so a call finishes only what is still left, and the
    /// same commit is never reported twice.
    fn resume_steps(
        &self,
        linked: &Linked,
        branch: &str,
        base: &Base,
        agent_cli: Option<&AgentCli>,
    ) -> Result<String, StepError> {
        let issue = linked.issue.id.as_ref();
        let key = &linked.issue.key;
        let mut commits = self.git.commits_since(&base.commit)?;
        if !commits.iter().any(|commit| step_of(commit, issue)) {
            return Err(StepError::NothingChanged);
        }
        let timeline = self.multica.timeline(&linked.issue.id)?;
        let unpushed = !self.git.is_pushed(branch)?;
        if !unpushed && unreported(&commits, issue, &timeline).is_empty() {
            return Err(StepError::NothingChanged);
        }
        self.ensure_comments_read(&linked.issue, "finish_step")?;
        let mut told = String::new();
        let pushed = !unpushed || self.push_lacking(&linked.issue, base, branch, &mut told)?;
        if unpushed {
            // A push that stacked on the remote's commits rewrote this checkout's.
            commits = self.git.commits_since(&base.commit)?;
        }
        let unreported = unreported(&commits, issue, &timeline)
            .into_iter()
            .map(|(at, commit)| Ok((at, commit, self.git.step_message(&commit.sha)?)))
            .collect::<Result<Vec<_>, GitError>>()?;

        let mut left = !pushed;
        let in_flight = (!unreported.is_empty()).then(|| {
            work_in_flight::gather(
                &self.multica,
                &self.git,
                &linked.issue,
                base,
                Plans::Skipped,
                jiff::Timestamp::now(),
            )
        });
        let pictures_declared = base
            .contract
            .as_ref()
            .is_some_and(|contract| contract.evidence.pictures.is_some());
        for (at, commit, message) in &unreported {
            let outside = outside_commits(&commits[at + 1..], issue);
            let report = StepReport {
                title: &message.title,
                summary: &message.summary,
                commit: &commit.sha,
                base: &base.commit,
                branch,
                plan: message.plan_revision_number.map(|number| {
                    match message.approved_by.as_deref() {
                        None => Plan::Posted { number },
                        Some(by) => Plan::Approved {
                            number,
                            by: approver_of(by),
                        },
                    }
                }),
                checks: step_report::Checks::Unrecorded,
                push: if pushed {
                    step_report::Push::Pushed
                } else {
                    step_report::Push::Failed
                },
                outside_commits: &outside,
                pictures: pictures_declared.then(|| Pictures::Unpictured(LATE_PICTURES.to_owned())),
                overlaps: in_flight.as_ref().map(overlaps_of),
                agent_cli,
                sources: None,
            };
            let _ = match self.multica.comment(
                &linked.issue.id,
                linked.reply_to.as_ref(),
                &report.fitted().0,
            ) {
                Ok(_) => write!(
                    told,
                    " Posted the step report of {} \"{}\" on {key}, which it lacked.",
                    commit.sha.short(),
                    message.title
                ),
                Err(error) => {
                    left = true;
                    write!(
                        told,
                        " Could not post the step report of {} on {key}: {error}",
                        commit.sha.short()
                    )
                }
            };
        }
        if let Some(Err(error)) = &in_flight {
            let _ = write!(
                told,
                "\nThe work in flight could not be gathered, so the step reports say their overlaps are unknown: {error}"
            );
        }
        if left {
            told.push_str(RESUME);
        }
        Ok(told.trim_start().to_owned())
    }

    /// Pushes `branch`, whose commits the remote lacks, unless the step tools may no longer write
    /// `issue`'s branch, and says in `told` how it went; whether the push went through. When the
    /// remote holds commits this checkout lacks, the unpushed commits are stacked on them and
    /// pushed once the step's checks, as `base` declares them, pass on the combined work: the
    /// commits were each checked before, but never with the remote's.
    fn push_lacking(
        &self,
        issue: &Issue,
        base: &Base,
        branch: &str,
        told: &mut String,
    ) -> Result<bool, StepError> {
        self.ensure_writer_still(issue)?;
        let Err(refused) = self.git.push(branch) else {
            let _ = write!(
                told,
                "Pushed `{branch}` up to {}, which the remote lacked.",
                self.git.head()?.short()
            );
            return Ok(true);
        };
        let error = match stacking::after_refusal(
            &self.git,
            branch,
            None,
            self.run.is_some(),
            "finish_step",
        )? {
            Refused::Unexplained => refused,
            Refused::Unstacked(unstacked) => return Err(StepError::NotStacked(unstacked)),
            Refused::Stacked(received) => {
                let declared = base
                    .contract
                    .as_ref()
                    .map_or(&[][..], |contract| &contract.checks);
                if let Checked::Failed(failure) =
                    checks::run(self.git.root(), declared, CheckWhen::Step)
                        .map_err(StepError::Checks)?
                {
                    return Err(StepError::StackedCheckFailed {
                        branch: branch.to_owned(),
                        received,
                        failure: Box::new(failure),
                    });
                }
                self.ensure_writer_still(issue)?;
                match self.git.push(branch) {
                    Ok(()) => {
                        let _ = write!(
                            told,
                            "`{branch}` on the remote held {}, which this checkout lacked; its unpushed commits follow them now, passed the checks on the combined work, and were pushed up to {}.",
                            Commits(&received),
                            self.git.head()?.short()
                        );
                        return Ok(true);
                    }
                    Err(error) => error,
                }
            }
        };
        let _ = write!(
            told,
            "Could not push `{branch}`, so the remote may still lack its commits:\n{error}\n"
        );
        Ok(false)
    }

    /// Hands the issue's work over for review: runs every check, pushes the branch, opens or
    /// updates its pull request by the contract's command and posts where it is on the issue.
    pub(crate) fn open_pull_request(&self, title: &str, body: &str) -> Result<String, StepError> {
        let title = title.trim();
        if title.is_empty() || title.contains('\n') {
            return Err(StepError::PullRequestTitle);
        }
        let _held = self.hold_checkout()?;
        let linked = self.linked()?;
        self.ensure_writer(&linked.issue)?;
        let branch = linked.branch.clone();
        let base = self.base(&linked.issue)?;
        let Some((contract, command)) = base.contract.as_ref().and_then(|contract| {
            contract
                .pull_request
                .as_ref()
                .map(|command| (contract, command))
        }) else {
            return Err(StepError::NoPullRequestCommand { branch });
        };
        if self.git.has_changes()? {
            return Err(StepError::UncommittedChanges);
        }
        let commits = self.git.commits_since(&base.commit)?;
        if commits.is_empty() {
            return Err(StepError::NothingToReview { branch });
        }
        read_branch_contract(&self.git, &self.git.head()?)
            .map_err(StepError::PullRequestContractRefused)?;
        let (reviewed, drift) = self.review(&base, &linked, contract.approval.plan.is_some())?;
        let passed = match checks::run(self.git.root(), &contract.checks, CheckWhen::PullRequest)
            .map_err(StepError::Checks)?
        {
            Checked::AllPassed(passed) => passed,
            Checked::Failed(failure) => {
                return Err(StepError::PullRequestCheckFailed(Box::new(failure)));
            }
        };
        self.ensure_comments_read(&linked.issue, "open_pull_request")?;
        self.ensure_writer_still(&linked.issue)?;
        self.push_for_review(&branch)?;
        let base_branch = base.branch.name();
        let url = pull_request::open(
            self.git.root(),
            command,
            &Request {
                title,
                body: body.trim(),
                issue_key: &linked.issue.key,
                issue_branch: &branch,
                base_branch,
            },
        )?;
        let head = self.git.head()?;
        let issue = &linked.issue.id;
        let read = reviewed.as_ref().ok();
        let commits_held = Held::all(
            &commits,
            issue,
            read.map(|reviewed| reviewed.revisions.as_slice()),
        );
        let report = PullRequestReport {
            title,
            url: &url,
            issue_branch: &branch,
            base_branch,
            head: &head,
            passed: &passed,
            commits: &commits_held,
            plan: PlanState::of(&reviewed),
            pictures: contract.evidence.pictures.as_ref().map(|_| {
                PicturesAt::of(
                    &commits,
                    issue,
                    read.map(|reviewed| reviewed.timeline.as_slice()),
                    &base.commit,
                )
            }),
            sources: drift,
        };
        let posted =
            self.multica
                .comment(&linked.issue.id, linked.reply_to.as_ref(), &report.fitted());
        let mut told = tell_handed_over(
            &report,
            posted.map(drop),
            &linked.issue.key,
            self.run.is_some(),
        );
        told.push_str(&self.keep_status(&linked.issue, &StatusKey::in_review()));
        Ok(told)
    }

    /// Pushes `branch` for its pull request. When the remote holds commits this checkout lacks,
    /// the unpushed commits are stacked on them and nothing is pushed, so the call that hands the
    /// work over again checks the combined work first.
    fn push_for_review(&self, branch: &str) -> Result<(), StepError> {
        let Err(cause) = self.git.push(branch) else {
            return Ok(());
        };
        Err(
            match stacking::after_refusal(
                &self.git,
                branch,
                None,
                self.run.is_some(),
                "open_pull_request",
            )? {
                Refused::Unexplained => StepError::PushRefused {
                    branch: branch.to_owned(),
                    cause,
                },
                Refused::Stacked(received) => StepError::StackedReview {
                    branch: branch.to_owned(),
                    received,
                },
                Refused::Unstacked(unstacked) => StepError::NotStacked(unstacked),
            },
        )
    }

    /// What the issue's timeline holds for a review summary, judging the latest plan revision when
    /// the repository contract wants plans approved, or why it could not be read. The pull request
    /// opens either way: the summary says what is not known.
    fn reviewed(
        &self,
        issue: &Issue,
        wants_approval: bool,
        sources: Option<&Sources>,
    ) -> Result<Reviewed, String> {
        let timeline = self
            .multica
            .timeline(&issue.id)
            .map_err(|error| error.to_string())?;
        let revisions = plan_revision::revisions(&timeline).map_err(|error| error.to_string())?;
        let judged = if wants_approval {
            Some(
                self.judge(&timeline, &revisions, issue, sources)
                    .map_err(|error| error.to_string())?,
            )
        } else {
            None
        };
        Ok(Reviewed {
            timeline,
            revisions,
            judged,
        })
    }

    /// Posts `report` on the linked issue, with the pictures that differ attached.
    fn post_report(
        &self,
        linked: &Linked,
        report: &StepReport<'_>,
        pictured: Option<&Result<(TempDir, PictureComparison), Unpictured>>,
    ) -> Result<(), MulticaError> {
        let (content, attached) = report.fitted();
        match pictured {
            Some(Ok((shown, _))) if !attached.is_empty() => self.multica.comment_attaching(
                &linked.issue.id,
                linked.reply_to.as_ref(),
                &content,
                shown.path(),
                &attached,
            ),
            _ => self
                .multica
                .comment(&linked.issue.id, linked.reply_to.as_ref(), &content),
        }
        .map(drop)
    }

    /// The approval of the latest plan revision when the contract wants one, refused when it is
    /// not approved, or `None` when the contract wants none.
    fn approved(
        &self,
        base: &Base,
        timeline: &[TimelineEntry],
        revisions: &[PlanRevision],
        issue: &Issue,
        sources: Option<&Sources>,
    ) -> Result<Option<Approved>, StepError> {
        match base
            .contract
            .as_ref()
            .and_then(|contract| contract.approval.plan)
        {
            None => Ok(None),
            Some(Approver::AnotherMember) => self
                .judge(timeline, revisions, issue, sources)?
                .map(Some)
                .map_err(|reason| StepError::NotApproved {
                    key: issue.key.clone(),
                    reason,
                    in_run: self.run.is_some(),
                }),
        }
    }

    /// Judges the latest of `revisions`, reading the status catalog and the identity the step
    /// tools write as, against the requirement sources `sources` when the contract declares them.
    fn judge(
        &self,
        timeline: &[TimelineEntry],
        revisions: &[PlanRevision],
        issue: &Issue,
        sources: Option<&Sources>,
    ) -> Result<Result<Approved, Unapproved>, StepError> {
        let writer = self.writer()?;
        let catalog = self.multica.status_catalog()?;
        Ok(approval::judge(
            timeline,
            revisions,
            issue,
            &catalog,
            Some(&writer),
            sources,
        ))
    }

    /// The requirement sources as they are now, when the contract at `base` declares a command
    /// that reads them.
    fn sources(
        &self,
        base: &Base,
        issue: &Issue,
        branch: &str,
    ) -> Result<Option<Sources>, StepError> {
        let Some(command) = base
            .contract
            .as_ref()
            .and_then(|contract| contract.requirements.as_ref())
        else {
            return Ok(None);
        };
        let asked = Asked {
            issue_key: issue.key.as_ref(),
            issue_branch: branch,
            base_branch: base.branch.name(),
        };
        Ok(Some(requirement_sources::read(&self.git, command, &asked)?))
    }

    /// What the issue's timeline holds for the review summary, judged against the requirement
    /// sources when the contract at `base` declares them, and how those sources stand to the latest
    /// plan revision. A contract that refuses changed sources refuses here, and also when the
    /// revisions could not be read to compare them with.
    fn review(
        &self,
        base: &Base,
        linked: &Linked,
        wants_approval: bool,
    ) -> Result<(Result<Reviewed, String>, Option<Drift>), StepError> {
        let sources = self.sources(base, &linked.issue, &linked.branch)?;
        let reviewed = self.reviewed(&linked.issue, wants_approval, sources.as_ref());
        let drift = match (&reviewed, &sources) {
            (_, None) => None,
            (Ok(reviewed), Some(_)) => drift_of(
                base,
                reviewed.revisions.last(),
                sources.as_ref(),
                StepError::PullRequestSourcesChanged,
            )?,
            (Err(reason), Some(_)) => {
                if on_change(base) == Some(ChangedSources::Refuse) {
                    return Err(StepError::PullRequestSourcesUncompared(reason.clone()));
                }
                None
            }
        };
        Ok((reviewed, drift))
    }

    /// The base of `issue`'s work in this checkout: its base branch, the commit HEAD's branch
    /// started from there and the repository contract at that commit.
    fn base(&self, issue: &Issue) -> Result<Base, StepError> {
        let branch = BaseBranch::of_issue(&self.multica, &self.git, issue)?;
        Ok(Base::read(&self.git, branch)?)
    }

    /// Whether the issue's plans need approval at `base` and, if they do, whether the latest is
    /// approved.
    fn approval_state(
        &self,
        base: &Result<Base, String>,
        timeline: &[TimelineEntry],
        revisions: &[PlanRevision],
        issue: &Issue,
        branch: &str,
    ) -> ApprovalState {
        let base = match base {
            Ok(base) => base,
            Err(error) => return ApprovalState::Unknown(error.clone()),
        };
        match base
            .contract
            .as_ref()
            .and_then(|contract| contract.approval.plan)
        {
            None => ApprovalState::NotRequired,
            Some(Approver::AnotherMember) => match self
                .sources(base, issue, branch)
                .and_then(|sources| self.judge(timeline, revisions, issue, sources.as_ref()))
            {
                Ok(judged) => ApprovalState::Judged(judged),
                Err(error) => ApprovalState::Unknown(error.to_string()),
            },
        }
    }

    /// Pictures the base commit and the step commit and compares them. The pictures that differ are
    /// copied into the returned folder, which lives until the step report that attaches them is
    /// posted.
    fn picture(
        &self,
        base: &Base,
        command: &PicturesCommand,
    ) -> Result<(TempDir, PictureComparison), Unpictured> {
        let before = pictures::of_base(&self.git, base, command)?;
        let scratch = tempfile::tempdir().map_err(|error| Unpictured::io(Side::Step, error))?;
        let after = pictures::take(
            command,
            self.git.root(),
            &scratch.path().join("taken"),
            Side::Step,
        )?;
        let shown = tempfile::tempdir().map_err(|error| Unpictured::io(Side::Step, error))?;
        let comparison = pictures::compare(&before, &after, shown.path())
            .map_err(|error| Unpictured::io(Side::Step, error))?;
        Ok((shown, comparison))
    }

    /// Runs the step's checks, and confirms that what they were meant to cover did not change
    /// while they ran: the files to commit, the issue's latest plan revision of `revisions`, and
    /// the approval `approved` it had.
    fn check_step(
        &self,
        base: &Base,
        issue: &Issue,
        revisions: &[PlanRevision],
        approved: Option<&Approved>,
        sources: Option<&Sources>,
    ) -> Result<Vec<checks::Passed>, StepError> {
        let declared = base
            .contract
            .as_ref()
            .map_or(&[][..], |contract| &contract.checks);
        let tree = self.git.tree_of_changes()?;
        let kept = self
            .checked
            .take()
            .filter(|kept| kept.tree == tree && kept.base == base.commit);
        let passed = match kept {
            Some(kept) => kept.passed,
            None => match checks::run(self.git.root(), declared, CheckWhen::Step)
                .map_err(StepError::Checks)?
            {
                Checked::AllPassed(passed) => passed,
                Checked::Failed(failure) => return Err(StepError::CheckFailed(Box::new(failure))),
            },
        };
        let issue_now = self.multica.issue(issue.id.as_ref())?;
        let timeline_now = self.multica.timeline(&issue.id)?;
        let revisions_now = plan_revision::revisions(&timeline_now)?;
        if latest_of(&revisions_now) != latest_of(revisions)
            || self
                .approved(base, &timeline_now, &revisions_now, &issue_now, sources)?
                .as_ref()
                != approved
        {
            return Err(StepError::ChangedDuringChecks {
                what: "the issue's latest plan revision or its approval",
            });
        }
        let unread = self.has_unread_comments(issue)?;
        // Compared last, so a file changed while Multica was read is caught too, and only the
        // moment before the commit is left uncompared.
        if self.git.tree_of_changes()? != tree {
            return Err(StepError::ChangedDuringChecks {
                what: "the files to commit",
            });
        }
        if unread {
            let checks_kept = !passed.is_empty();
            *self.checked.borrow_mut() = Some(CheckedFiles {
                tree,
                base: base.commit.clone(),
                passed,
            });
            return Err(StepError::NewCommentsFirst {
                key: issue.key.clone(),
                tool: "finish_step",
                checks_kept,
            });
        }
        Ok(passed)
    }

    /// Refuses `tool` while the issue has comments the checkout has not read, as
    /// [`Self::has_unread_comments`] tells.
    fn ensure_comments_read(&self, issue: &Issue, tool: &'static str) -> Result<(), StepError> {
        if self.has_unread_comments(issue)? {
            return Err(StepError::NewCommentsFirst {
                key: issue.key.clone(),
                tool,
                checks_kept: false,
            });
        }
        Ok(())
    }

    /// Whether a local session's issue has comments the checkout has not read, which hold back what
    /// the step tools would write until the step boundary has shown them and marked them read. A
    /// run's comments are Multica's to deliver.
    fn has_unread_comments(&self, issue: &Issue) -> Result<bool, StepError> {
        if self.run.is_some() {
            return Ok(false);
        }
        let unread = new_comments::read_new(
            &self.git,
            &self.multica,
            issue,
            &new_comments::Listing::default(),
        )?;
        Ok(!unread.heard().is_empty())
    }

    /// Holds this checkout for one writing call, so another session's step tools in it are
    /// refused until the call ends rather than mixing their work into this one. The lock goes with
    /// the process, so a session that dies holds nothing.
    fn hold_checkout(&self) -> Result<File, StepError> {
        let path = self.git.git_dir()?.join("steprail.lock");
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(StepError::Hold)?;
        match file.try_lock() {
            Ok(()) => Ok(file),
            Err(TryLockError::WouldBlock) => Err(StepError::CheckoutBusy),
            Err(TryLockError::Error(error)) => Err(StepError::Hold(error)),
        }
    }

    /// The identity the step tools write as: the run's agent in a run, or the member `multica` is
    /// signed in as.
    fn writer(&self) -> Result<Writer, StepError> {
        Ok(match &self.run {
            Some(run) => Writer::Agent(run.agent.clone()),
            None => Writer::Member(self.multica.signed_in_user()?.id),
        })
    }

    /// Refuses unless the step tools may write the branch of `issue`, read again now: its assignee
    /// can change and it can finish while a step's checks run.
    fn ensure_writer_still(&self, issue: &Issue) -> Result<(), StepError> {
        self.ensure_writer(&self.multica.issue(issue.key.as_ref())?)
    }

    /// Whether the step tools may write `issue`'s branch now, as `issue` stands.
    fn writing(&self, issue: &Issue) -> Result<Result<(), Barred>, StepError> {
        let catalog = self.multica.status_catalog()?;
        Ok(self.writer()?.may_write(&self.multica, issue, &catalog)?)
    }

    /// Refuses unless the step tools may write the branch of `issue` as it stands.
    fn ensure_writer(&self, issue: &Issue) -> Result<(), StepError> {
        self.writing(issue)?.map_err(|barred| StepError::NotWriter {
            key: issue.key.clone(),
            named: self.name_of(&barred),
            barred,
            in_run: self.run.is_some(),
        })
    }

    /// What `open_issue` adds about writing `issue`'s branch: nothing when this session may, and
    /// otherwise why not and what changes that, or that it could not be read.
    fn writer_note(&self, issue: &Issue) -> String {
        match self.writing(issue) {
            Ok(Ok(())) => String::new(),
            Ok(Err(barred)) => format!(
                "\n\n{}.",
                BarredFrom {
                    key: &issue.key,
                    barred: &barred,
                    named: self.name_of(&barred).as_deref(),
                    in_run: self.run.is_some(),
                }
            ),
            Err(error) => format!(
                "\n\nWhether this session may write {}'s branch could not be read, so the step tools will ask again before they write: {error}",
                issue.key
            ),
        }
    }

    /// The name Multica gives the assignee `barred` names, or `None` when it names none or the
    /// names could not be read, in which case the assignee is told by its id.
    fn name_of(&self, barred: &Barred) -> Option<String> {
        let Barred::AssignedElsewhere(assignee) = barred else {
            return None;
        };
        match assignee {
            Assignee::Member(user) => named(self.multica.members(), user),
            Assignee::Agent(agent) => named(self.multica.agents(), agent),
            Assignee::Squad(squad) => named(self.multica.squads(), squad),
            Assignee::Other(_) => None,
        }
    }

    /// The issue the session is linked to: the run's issue in a run, on the branch it records, or
    /// the issue that records a local session's branch.
    fn linked(&self) -> Result<Linked, StepError> {
        if let Some(run) = &self.run {
            let run_issue = self
                .multica
                .run_issue(run)?
                .ok_or(StepError::RunWithoutIssue)?;
            let issue = self.multica.issue(run_issue.issue.as_ref())?;
            let branch = issue_branch::recorded(&issue)?
                .ok_or_else(|| StepError::NoRecordedBranch {
                    key: issue.key.clone(),
                })?
                .to_owned();
            return Ok(Linked {
                issue,
                branch,
                run: Some(run.run.clone()),
                reply_to: run_issue.trigger_comment,
            });
        }
        let branch = self.git.current_branch()?.ok_or(StepError::NotLinked)?;
        let listed = issue_branch::issue_on(
            &self.multica,
            &self.multica.status_catalog()?,
            &branch,
            &self.git.repository()?,
        )?
        .issue()
        .ok_or(StepError::NotLinked)?;
        Ok(Linked {
            // Read by itself, the issue names the issues waiting on it, which a listing leaves out.
            issue: self.multica.issue(listed.id.as_ref())?,
            branch,
            run: None,
            reply_to: None,
        })
    }
}

/// The name `listed` gives `id`, when it could be read and names it.
fn named<Id: PartialEq>(listed: Result<Vec<Named<Id>>, MulticaError>, id: &Id) -> Option<String> {
    listed
        .ok()?
        .into_iter()
        .find(|named| named.id == *id)
        .map(|named| named.name)
}

/// Whether `commit` is a step commit of `issue`.
fn step_of(commit: &LoggedCommit, issue: &str) -> bool {
    commit.issues.iter().any(|value| value == issue)
}

/// The step commits of `issue` among `commits`, oldest first, that no step report in `timeline`
/// names, each with where it sits in `commits`.
fn unreported<'c>(
    commits: &'c [LoggedCommit],
    issue: &str,
    timeline: &[TimelineEntry],
) -> Vec<(usize, &'c LoggedCommit)> {
    commits
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, commit)| {
            step_of(commit, issue) && !step_report::reported(timeline, &commit.sha)
        })
        .collect()
}

/// The commits of `commits`, newest first, before the first step commit of `issue` among them,
/// that carry no `Steprail-Issue` trailer. A commit with another issue's trailer is a step commit
/// `title` trimmed, refused when it cannot be a commit subject or when it and `summary` leave the
/// step report no room for its own lines in a Multica comment: a step's report is posted after its
/// commit, which keeps them.
fn step_title<'t>(title: &'t str, summary: &str) -> Result<&'t str, StepError> {
    let title = title.trim();
    if title.is_empty() || title.contains('\n') {
        return Err(StepError::Title);
    }
    let chars = title.chars().count() + summary.trim().chars().count();
    let most = COMMENT_MAX_CHARS - step_report::REPORT_ROOM;
    if chars > most {
        return Err(StepError::Summary { chars, most });
    }
    Ok(title)
}

/// of that issue, as on a branch stacked on another, and is not counted.
fn outside_commits(commits: &[LoggedCommit], issue: &str) -> Vec<LoggedCommit> {
    commits
        .iter()
        .take_while(|commit| !commit.issues.iter().any(|value| value == issue))
        .filter(|commit| commit.issues.is_empty())
        .cloned()
        .collect()
}

/// What a step report says of the overlaps, from the work in flight `in_flight` gathered.
fn overlaps_of(in_flight: &Result<WorkInFlight, GatherError>) -> Overlaps<'_> {
    match in_flight {
        Ok(gathered) => Overlaps::Gathered {
            overlapping: gathered
                .shown
                .iter()
                .filter(|in_flight| !in_flight.overlaps.is_empty())
                .map(|in_flight| (&in_flight.issue.key, &in_flight.overlaps[..]))
                .collect(),
            sharing: gathered
                .shown
                .iter()
                .filter(|in_flight| !in_flight.shared.is_empty())
                .map(|in_flight| (&in_flight.issue.key, &in_flight.shared[..]))
                .collect(),
            unknown: &gathered.unknown,
        },
        Err(_) => Overlaps::Unknown,
    }
}

/// Who a `Steprail-Approved-By` trailer names, as a step report shows an approver: the name, or the
/// user id when it gives none. The trailer's name holds no angle brackets.
fn approver_of(trailer: &str) -> &str {
    match trailer.split_once(" <") {
        Some((name, _)) => name,
        None => trailer.trim_start_matches('<').trim_end_matches('>'),
    }
}

/// Tells the agent which unfinished issues' work meets this step's: by paths both changed, and by
/// scopes both snapshots name.
fn tell_meeting(told: &mut String, report: &StepReport<'_>) {
    if let Some(Overlaps::Gathered { overlapping, .. }) = &report.overlaps
        && !overlapping.is_empty()
    {
        let keys: Vec<String> = overlapping.iter().map(|(key, _)| key.to_string()).collect();
        let _ = write!(
            told,
            "\nThis branch changed paths that the work of {}, pushed or published, changed too; the step report lists them. Read list_work_in_flight if the plan should say how they meet.",
            keys.join(", ")
        );
    }
    if let Some(Overlaps::Gathered { sharing, .. }) = &report.overlaps
        && !sharing.is_empty()
    {
        let keys: Vec<String> = sharing.iter().map(|(key, _)| key.to_string()).collect();
        let _ = write!(
            told,
            "\nThis issue's snapshot names scopes that the snapshots of {} name too; the step report lists them, and each publish tells those issues on their own. Read list_work_in_flight if the plan should say how they meet.",
            keys.join(", ")
        );
    }
}

/// What `finish_step` tells the agent once the step is committed.
fn tell_finished(
    report: &StepReport<'_>,
    pushed: &Result<(), GitError>,
    posted: &Result<(), MulticaError>,
    pictured: Option<&Result<(TempDir, PictureComparison), Unpictured>>,
    unknown_in_flight: Option<&GatherError>,
    key: &IssueKey,
) -> String {
    let mut told = format!("Committed {} on `{}`", report.commit.short(), report.branch);
    match pushed {
        Ok(()) => told.push_str(" and pushed it."),
        Err(error) => {
            let _ = write!(
                told,
                ", but the push did not succeed, so the remote may lack it:\n{error}\n"
            );
        }
    }
    match report.checks {
        step_report::Checks::NoContract => {
            let _ = write!(
                told,
                "\nNo checks ran: the base commit has no `{}`.",
                RepoContract::FILE
            );
        }
        step_report::Checks::Passed([]) => {
            told.push_str("\nNo checks ran: the repository contract declares none.");
        }
        step_report::Checks::Passed(passed) => {
            let _ = write!(told, "\nChecks passed: {}.", checks::list(passed));
        }
        step_report::Checks::Unrecorded => {
            told.push_str(
                "\nThe checks passed; their results were only in the call that committed the step.",
            );
        }
    }
    match pictured {
        None => {}
        Some(Ok((_, comparison))) => {
            let (changed, added, removed) = comparison.counts();
            let _ = write!(
                told,
                "\nPictures: {changed} changed, {added} added, {removed} removed, {} the same.",
                comparison.same.len()
            );
        }
        Some(Err(unpictured)) => {
            let _ = write!(
                told,
                "\nThe step stands without pictures, as its report says: {unpictured}"
            );
        }
    }
    match posted {
        Ok(()) => {
            let _ = write!(told, "\nPosted the step report on {key}.");
        }
        Err(error) => {
            let _ = write!(told, "\nCould not post the step report on {key}: {error}");
        }
    }
    if let Some(drift) = report.sources {
        let _ = write!(told, "\nCommitted under the plan as it was, but {drift}.");
    }
    if pushed.is_err() || posted.is_err() {
        told.push_str(RESUME);
    }
    if let Some(error) = unknown_in_flight {
        let _ = write!(
            told,
            "\nThe work in flight could not be gathered, so the step report says its overlaps are unknown: {error}"
        );
    }
    tell_meeting(&mut told, report);
    match report.outside_commits.len() {
        0 => {}
        1 => told.push_str(
            "\n1 commit since the last step was made outside the step tools, and the step report lists it. \
             Commit only through finish_step.",
        ),
        count => {
            let _ = write!(
                told,
                "\n{count} commits since the last step were made outside the step tools, and the step report lists them. \
                 Commit only through finish_step."
            );
        }
    }
    told
}

/// What `open_pull_request` tells the agent once the pull request is opened or updated and its
/// review summary `posted` on the issue `key`, or not.
fn tell_handed_over(
    report: &PullRequestReport<'_>,
    posted: Result<(), MulticaError>,
    key: &IssueKey,
    in_run: bool,
) -> String {
    let mut told = format!(
        "The pull request {} holds `{}` up to {} for `{}`. Checks passed: {}.",
        report.url,
        report.issue_branch,
        report.head.short(),
        report.base_branch,
        if report.passed.is_empty() {
            "none declared".to_owned()
        } else {
            checks::list(report.passed)
        }
    );
    let _ = match posted {
        Ok(()) => write!(told, " Posted it on {key}."),
        Err(error) => write!(told, " Could not post it on {key}: {error}"),
    };
    if let Some(drift) = report.sources {
        let _ = write!(
            told,
            " It holds the work under the plan as it was, but {drift}."
        );
    }
    if in_run {
        told.push_str(" Move the issue as the workspace's workflow says for work awaiting review, then end this run.");
    }
    told
}

/// Which comment holds the latest of `revisions`, and when it last changed.
fn latest_of(revisions: &[PlanRevision]) -> Option<(&CommentId, jiff::Timestamp)> {
    revisions
        .last()
        .map(|revision| (&revision.comment.id, revision.comment.updated_at))
}

/// What the contract at `base` does with changed requirement sources, when it declares them.
fn on_change(base: &Base) -> Option<ChangedSources> {
    base.contract
        .as_ref()
        .and_then(|contract| contract.requirements.as_ref())
        .map(|command| command.on_change)
}

/// How the requirement sources `sources` stand to the latest plan revision `latest`, refused as
/// `refused` says when they no longer match it and the contract wants that refused.
fn drift_of(
    base: &Base,
    latest: Option<&PlanRevision>,
    sources: Option<&Sources>,
    refused: fn(Drift) -> StepError,
) -> Result<Option<Drift>, StepError> {
    let Some(drift) = sources.and_then(|now| requirement_sources::drift(latest, now)) else {
        return Ok(None);
    };
    match on_change(base) {
        Some(ChangedSources::Refuse) => Err(refused(drift)),
        Some(ChangedSources::Report) | None => Ok(Some(drift)),
    }
}

/// The step report's plan line: the revision the step was made under, and who approved it.
fn plan_line<'a>(
    latest: Option<&PlanRevision>,
    approved: Option<&'a Approved>,
) -> Option<Plan<'a>> {
    let latest = latest?;
    Some(match approved {
        None => Plan::Posted {
            number: latest.number,
        },
        Some(approved) => Plan::Approved {
            number: approved.number,
            by: approved.by(),
        },
    })
}

/// The trailers of a step commit on the linked issue, made under `revision` when the issue has
/// one, with the `approved` judgment when the repository contract requires approval.
fn step_trailers(
    linked: &Linked,
    revision: Option<&PlanRevision>,
    approved: Option<&Approved>,
) -> StepTrailers {
    StepTrailers {
        issue: linked.issue.id.to_string(),
        issue_key: linked.issue.key.to_string(),
        plan_revision: revision.map(|revision| PlanRevisionTrailers {
            comment: revision.comment.id.to_string(),
            number: revision.number,
            approval: approved.map(|approved| ApprovalTrailers {
                by: ApprovingMember {
                    name: approved.name.clone(),
                    user: approved.user.to_string(),
                },
                at: approved.at,
                activity: approved.activity.to_string(),
            }),
        }),
        run: linked.run.as_ref().map(ToString::to_string),
    }
}

/// The base branch `branch` holds, or why it cannot be told, as one sentence.
fn describe_base_branch(branch: Result<&BaseBranch, &BaseBranchError>) -> String {
    match branch {
        Ok(branch) => branch.describe(),
        Err(error) => format!("The base branch cannot be told: {error}"),
    }
}

/// Where the issue stands in the plan of work: its parent and stage, and what it waits on.
fn describe_place(text: &mut String, issue: &Issue, parent: Option<&Issue>) {
    if let Some(parent) = parent {
        let _ = write!(text, "A sub-issue of {} \"{}\"", parent.key, parent.title);
        let _ = match issue.stage {
            Some(stage) => writeln!(
                text,
                ", in stage {stage}; a later stage waits for every earlier one."
            ),
            None => writeln!(text, "."),
        };
    }
    let waits: Vec<String> = issue
        .blockers
        .iter()
        .filter(|blocker| !blocker.closed)
        .map(|blocker| format!("{} \"{}\"", blocker.key, blocker.title))
        .collect();
    if !waits.is_empty() {
        let _ = writeln!(
            text,
            "It waits on {}: Multica starts no run of it until they are finished.",
            waits.join(", ")
        );
    }
}

/// The issue's latest plan revision and whether it is approved.
fn describe_plan(text: &mut String, plan: &Planned) {
    match plan {
        Planned::Unreadable(error) => {
            let _ = write!(text, "\nThe plan revisions cannot be read: {error}\n");
        }
        Planned::Read {
            revisions,
            approval,
        } => {
            match revisions.last() {
                None => text.push_str("\nNo plan revision yet.\n"),
                Some(revision) => {
                    let _ = write!(
                        text,
                        "\nPlan revision {} ({}):\n{}\n",
                        revision.number, revision.comment.id, revision.plan
                    );
                }
            }
            let _ = match approval {
                ApprovalState::NotRequired => {
                    writeln!(text, "Approval: the repository needs none for its plans.")
                }
                ApprovalState::Judged(Ok(approved)) => {
                    writeln!(text, "Approval: approved by {}.", approved.by())
                }
                ApprovalState::Judged(Err(unapproved)) => {
                    writeln!(text, "Approval: not yet; {unapproved}.")
                }
                ApprovalState::Unknown(error) => {
                    writeln!(text, "Approval: cannot be judged: {error}")
                }
            };
        }
    }
}

/// An issue as the agent reads it from `open_issue`.
fn describe(
    issue: &Issue,
    parent: Option<&Issue>,
    branch: &str,
    followed: &Followed,
    base_branch: Result<&BaseBranch, &BaseBranchError>,
    plan: &Planned,
    comments: &[Comment],
) -> String {
    let mut text = format!(
        "{key}: {title}\nStatus: {status}\nId: {id}\n",
        key = issue.key,
        title = issue.title,
        status = issue.status,
        id = issue.id,
    );
    let _ = writeln!(text, "Branch: `{branch}`, {}", followed.how());
    let _ = writeln!(text, "{}", describe_base_branch(base_branch));
    describe_place(&mut text, issue, parent);
    let description = issue.description.trim();
    let _ = write!(
        text,
        "\nDescription:\n{}\n",
        if description.is_empty() {
            "(none)"
        } else {
            description
        }
    );
    describe_plan(&mut text, plan);
    let comments: Vec<&Comment> = comments.iter().filter(|comment| !comment.deleted).collect();
    if comments.is_empty() {
        text.push_str("\nNo comments.\n");
        return text;
    }
    let _ = writeln!(
        text,
        "\nComments of the {RECENT_THREADS} most recently active threads, as Multica lists them:"
    );
    describe_comments(&mut text, comments);
    text
}

/// What `open_issue` adds for issue `key`'s new comments `unread`, which it then marks read, or why
/// they could not be read or marked read.
fn shown_and_marked_read(
    key: &IssueKey,
    unread: Result<new_comments::Unread, ReadError>,
) -> String {
    match unread {
        Err(error) => format!("\n\nThe issue's new comments could not be read: {error}"),
        Ok(unread) => {
            let told = describe_new_comments(key, unread.heard());
            match unread.mark_read() {
                Ok(_) => told,
                Err(error) => format!(
                    "{told}\n\nThis checkout could not mark these comments read, so a step boundary may show them again: {error}"
                ),
            }
        }
    }
}

/// What a tool adds to what it says for issue `key`'s new comments `heard`: nothing when there are
/// none.
fn describe_new_comments(key: &IssueKey, heard: &[Heard]) -> String {
    if heard.is_empty() {
        return String::new();
    }
    let mut text = format!(
        "\n\nNew comments on {key} that this checkout has not read, oldest first. Tell the person \
         what they say; a request that changes the work waits until the person decides on it.\n"
    );
    new_comments::describe_heard(&mut text, heard);
    text
}

/// Each of `comments` with who wrote it, when, and the comment it replies to.
fn describe_comments<'a>(text: &mut String, comments: impl IntoIterator<Item = &'a Comment>) {
    for comment in comments {
        new_comments::describe_comment(text, comment, None, None);
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::*;
    use crate::marker;

    /// The number the issue key `key`, such as `APP-12`, ends with.
    fn number_of(key: &str) -> u32 {
        key.rsplit_once('-').unwrap().1.parse().unwrap()
    }

    /// A `multica` that answers `issue get` with `get-<reference>.json` beside it when there is
    /// one, reading `issue-9` as APP-12, else with APP-7 or APP-8 when asked for one, refuses
    /// `issue-41`, and answers anything else with APP-12, which records the branch
    /// `steprail/APP-12` and is assigned to the signed-in member, kim, or to the run's agent,
    /// agent-1, while `assigned-to-agent` is beside it. It lists the comments since a time as `comments-since.json` holds them when there is
    /// one, else as `timeline.json` does, which holds no activity then, a
    /// comment's thread as `thread-<comment>.json` does or else as not found, and other comment
    /// listings as `comments.json` does. A listing filtered by a repository is `same-repository.json` when there is
    /// one, else empty; one filtered by a branch is `recorded.json` when there is one, else APP-12
    /// for that branch and nothing for another. It keeps the comment it is given,
    /// apart for another issue's, refuses one on APP-12 while `refuse-comments` is beside it, and
    /// refuses a blocker other than APP-7. It answers `issue timeline` with `timeline-<id>.json`
    /// when there is one, else `timeline.json`, adding a line to the file `edit-on-read` names
    /// first when there is one. It reads a squad as `squad.json` and its members as
    /// `squad-members.json`. It creates APP-13 in project-3, keeping the
    /// description in `created`, or refuses as Multica refuses a title an unfinished issue has while
    /// `refuse-create` is beside it, and keeps the arguments of each metadata write in
    /// `metadata-args`.
    const FAKE_MULTICA: &str = r#"#!/bin/sh
ASSIGNEE='"assignee_type": "member", "assignee_id": "kim"'
[ -f "$(dirname "$0")/assigned-to-agent" ] && ASSIGNEE='"assignee_type": "agent", "assignee_id": "agent-1"'
APP_12='{"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "description": null, "status": "todo", "project_id": "project-3", '"$ASSIGNEE"', "metadata": {"steprail.branch": "steprail/APP-12"}}'
case "$1 $2" in
  "issue get")
    ref="$3"; [ "$ref" = issue-9 ] && ref=APP-12
    [ -f "$(dirname "$0")/get-$ref.json" ] && { cat "$(dirname "$0")/get-$ref.json"; exit 0; }
    case "$ref" in
      issue-41) echo "issue not found" >&2; exit 1 ;;
      APP-7|APP-8) printf '{"id": "issue-%s", "identifier": "%s", "number": %s, "title": "Form", "description": null, "status": "todo", "project_id": "project-3"}' "${ref#APP-}" "$ref" "${ref#APP-}" ;;
      *) printf '%s' "$APP_12" ;;
    esac ;;
  "issue create")
    [ -f "$(dirname "$0")/refuse-create" ] && { echo "Active duplicate issue exists: APP-12 Sign-in (status: todo)." >&2; exit 1; }
    printf '%s\n' "$@" > "$(dirname "$0")/create-args"
    cat > "$(dirname "$0")/created"
    printf '%s' '{"id": "issue-13", "identifier": "APP-13", "number": 13, "title": "Reset", "description": null, "status": "todo", "project_id": "project-3"}' ;;
  "issue metadata") printf '%s\n' "$@" >> "$(dirname "$0")/metadata-args" ;;
  "project list") printf '%s' '[{"id": "project-3", "title": "App", "visibility": "workspace"}]' ;;
  "issue update")
    printf '%s\n' "$@" >> "$(dirname "$0")/update-args"
    [ "$5" = APP-7 ] || { echo "a blocker would make a cycle" >&2; exit 1; } ;;
  "issue comment")
    case "$3 $*" in
      "list "*--since*) cat "$(dirname "$0")/comments-since.json" 2>/dev/null || cat "$(dirname "$0")/timeline.json" 2>/dev/null || printf '[]'; exit 0 ;;
      "list "*--thread*)
        [ -f "$(dirname "$0")/thread-$6.json" ] || { echo "thread anchor not found in this issue" >&2; exit 4; }
        cat "$(dirname "$0")/thread-$6.json"; exit 0 ;;
      "list "*) cat "$(dirname "$0")/comments.json" 2>/dev/null || printf '[]'; exit 0 ;;
    esac
    [ "$4" = issue-9 ] || { cat > "$(dirname "$0")/comment-$4.md"; printf '%s' '{"id": "comment-2", "revision": 1}'; exit 0; }
    [ -f "$(dirname "$0")/refuse-comments" ] && { echo "the server is unavailable" >&2; exit 1; }
    cat > "$(dirname "$0")/comment.md"
    printf '%s\n' "$@" > "$(dirname "$0")/comment-args"
    find . -type f | sort > "$(dirname "$0")/comment-files"
    printf '%s' '{"id": "comment-1", "revision": 1}' ;;
  "issue timeline")
    [ -f "$(dirname "$0")/edit-on-read" ] && echo read >> "$(cat "$(dirname "$0")/edit-on-read")"
    cat "$(dirname "$0")/timeline-$3.json" 2>/dev/null || cat "$(dirname "$0")/timeline.json" 2>/dev/null || printf '[]' ;;
  "agent tasks") cat "$(dirname "$0")/tasks.json" 2>/dev/null || printf '[]' ;;
  "issue list")
    case "$*" in
      *--metadata*steprail.repository=*)
        cat "$(dirname "$0")/same-repository.json" 2>/dev/null || printf '{"issues": [], "has_more": false}' ;;
      *--metadata*)
        [ -f "$(dirname "$0")/recorded.json" ] && { cat "$(dirname "$0")/recorded.json"; exit 0; }
        case "$*" in
          *'steprail.branch=""steprail/APP-12""'*) printf '{"issues": [%s], "has_more": false}' "$APP_12" ;;
          *) printf '{"issues": [], "has_more": false}' ;;
        esac ;;
      *) cat "$(dirname "$0")/issues.json" 2>/dev/null || printf '{"issues": [], "has_more": false}' ;;
    esac ;;
  "project resource") cat "$(dirname "$0")/resources.json" 2>/dev/null || printf '[]' ;;
  "issue status") printf '%s\n' "$@" > "$(dirname "$0")/status-args" ;;
  "user profile") printf '%s' '{"id": "kim", "name": "Kim"}' ;;
  "squad get") cat "$(dirname "$0")/squad.json" ;;
  "squad member") cat "$(dirname "$0")/squad-members.json" ;;
  "workspace member") printf '%s' '[{"user_id": "lee", "name": "LEE"}]' ;;
  "issue-status list") printf '%s' '[{"key": "backlog", "category": "backlog"}, {"key": "todo", "category": "todo"}, {"key": "in_progress", "category": "in_progress"}, {"key": "done", "category": "done"}, {"key": "cancelled", "category": "cancelled"}]' ;;
  *) echo "unexpected: $*" >&2; exit 1 ;;
esac
"#;

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    /// A checkout on `steprail/APP-12` cloned from a bare remote whose default branch has
    /// `contract` as its `steprail.toml`, and a fake `multica` beside it.
    fn checkout(root: &Path, contract: &str) -> (PathBuf, StepTools) {
        checkout_with(root, &[("steprail.toml", contract)])
    }

    /// The same, with `files` in the first commit.
    fn checkout_with(root: &Path, files: &[(&str, &str)]) -> (PathBuf, StepTools) {
        let remote = root.join("remote.git");
        let work = root.join("work");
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
        git(
            root,
            &["clone", "--quiet", remote.to_str().unwrap(), "work"],
        );
        for setting in [
            ["user.name", "Someone"],
            ["user.email", "someone@example.com"],
            ["commit.gpgsign", "false"],
        ] {
            git(&work, &["config", setting[0], setting[1]]);
        }
        for (name, content) in files {
            fs::write(work.join(name), content).unwrap();
        }
        git(&work, &["add", "--all"]);
        git(&work, &["commit", "--quiet", "--message", "start"]);
        git(&work, &["push", "--quiet", "origin", "main"]);
        git(&work, &["remote", "set-head", "origin", "--auto"]);
        git(&work, &["switch", "--quiet", "--create", "steprail/APP-12"]);

        let multica = root.join("multica");
        fs::write(&multica, FAKE_MULTICA).unwrap();
        fs::set_permissions(&multica, fs::Permissions::from_mode(0o755)).unwrap();
        let tools = StepTools::new(Git::discover(&work).unwrap(), Multica::new(multica), None);
        (work, tools)
    }

    #[test]
    fn a_plan_that_needs_approval_parks_the_issue_and_an_unchanged_one_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let (_, tools) = checkout(
            root.path(),
            "version = 0\n[approval]\nplan = \"another_member\"\n",
        );
        let told = tools.post_plan("1. Add the form.", &[], None).unwrap();
        assert!(
            told.starts_with("Posted plan revision 1 on APP-12. The issue is in backlog"),
            "{told}"
        );
        let posted = fs::read_to_string(root.path().join("comment.md")).unwrap();
        assert!(
            posted.starts_with("플랜을 올렸습니다(리비전 1). 승인이 필요합니다.\n\n> **승인:** 이 플랜을 올린 사람이 아닌 워크스페이스의 member가")
                && posted.contains("\n\n### 플랜 리비전 1\n\n1. Add the form.\n")
                && posted.contains(" approver=another_member\n"),
            "{posted}"
        );
        assert_eq!(
            fs::read_to_string(root.path().join("status-args")).unwrap(),
            "issue\nstatus\nissue-9\nbacklog\n"
        );

        let timeline = serde_json::json!([{
            "type": "comment", "id": "comment-1", "actor_type": "member", "actor_id": "u1", "author_type": "member", "author_id": "u1",
            "created_at": "2026-11-29T10:00:00Z", "updated_at": "2026-11-29T10:00:00Z",
            "content": posted,
        }]);
        fs::write(root.path().join("timeline.json"), timeline.to_string()).unwrap();
        fs::write(
            root.path().join("get-APP-12.json"),
            r#"{"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "assignee_type": "member", "assignee_id": "kim", "status": "backlog", "project_id": "project-3"}"#,
        )
        .unwrap();
        assert!(matches!(
            tools.post_plan(" 1. Add the form. \n", &[], None),
            Err(StepError::PlanUnchanged { number: 1 })
        ));
    }

    #[test]
    fn a_plan_declares_its_planned_scopes_and_the_same_plan_with_other_scopes_declares_them_alone()
    {
        let root = tempfile::tempdir().unwrap();
        let (_, tools) = checkout(
            root.path(),
            "version = 0\n[scopes]\nrun = \"true\"\nprefixes = [\"unit:\"]\n",
        );
        let planned = |scopes: &[&str]| {
            let scopes: serde_json::Map<String, serde_json::Value> = scopes
                .iter()
                .map(|scope| {
                    (
                        (*scope).to_owned(),
                        serde_json::json!("2026-12-05T09:00:00Z"),
                    )
                })
                .collect();
            serde_json::json!({ "scopes": scopes }).to_string()
        };
        fs::write(
            root.path().join("issues.json"),
            serde_json::json!({"issues": [{"id": "issue-20", "identifier": "APP-20", "number": 20, "title": "Refunds",
                "status": "todo", "project_id": "project-3", "metadata": {"steprail.planned_scopes": planned(&["unit:refunds"])}}],
                "has_more": false})
            .to_string(),
        )
        .unwrap();
        let names = |names: &[&str]| {
            names
                .iter()
                .map(|name| (*name).to_owned())
                .collect::<Vec<_>>()
        };
        let metadata = || fs::read_to_string(root.path().join("metadata-args")).unwrap_or_default();

        assert!(matches!(
            tools.post_plan("1. Add the form.", &[], Some(&names(&["api:orders"]))),
            Err(StepError::PlannedScopes(DeclareError::Outside { .. }))
        ));
        assert!(!root.path().join("comment.md").exists() && metadata().is_empty());

        let told = tools
            .post_plan(
                "1. Add the form.",
                &[],
                Some(&names(&["unit:refunds", "unit:ledger"])),
            )
            .unwrap();
        assert!(
            told.contains(" Declared the planned scopes `unit:ledger`, `unit:refunds`. Other unfinished issues name the same scopes: APP-20: `unit:refunds` (planned there)."),
            "{told}"
        );
        assert!(metadata().contains("steprail.planned_scopes"));

        let posted = fs::read_to_string(root.path().join("comment.md")).unwrap();
        let timeline = serde_json::json!([{
            "type": "comment", "id": "comment-1", "actor_type": "member", "actor_id": "u1", "author_type": "member", "author_id": "u1",
            "created_at": "2026-11-29T10:00:00Z", "updated_at": "2026-11-29T10:00:00Z", "content": posted,
        }]);
        fs::write(root.path().join("timeline.json"), timeline.to_string()).unwrap();
        fs::write(
            root.path().join("get-APP-12.json"),
            serde_json::json!({"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in",
                "assignee_type": "member", "assignee_id": "kim", "status": "in_progress", "project_id": "project-3",
                "metadata": {"steprail.branch": "steprail/APP-12", "steprail.planned_scopes": planned(&["unit:ledger", "unit:refunds"])}})
            .to_string(),
        )
        .unwrap();
        assert!(matches!(
            tools.post_plan(
                "1. Add the form.",
                &[],
                Some(&names(&["unit:refunds", "unit:ledger"]))
            ),
            Err(StepError::PlanUnchanged { number: 1 })
        ));
        let narrowed = tools
            .post_plan("1. Add the form.", &[], Some(&names(&["unit:ledger"])))
            .unwrap();
        assert!(
            narrowed.starts_with(
                "Plan revision 1 on APP-12 already holds this plan. Declared the planned scopes `unit:ledger`."
            ),
            "{narrowed}"
        );
    }

    #[test]
    fn the_same_plan_for_a_changed_description_is_a_new_revision_that_says_so() {
        let root = tempfile::tempdir().unwrap();
        let (_, tools) = checkout(
            root.path(),
            "version = 0\n[approval]\nplan = \"another_member\"\n",
        );
        tools.post_plan("1. Add the form.", &[], None).unwrap();
        let posted = fs::read_to_string(root.path().join("comment.md")).unwrap();
        let timeline = serde_json::json!([{
            "type": "comment", "id": "comment-1", "actor_type": "member", "actor_id": "u1", "author_type": "member", "author_id": "u1",
            "created_at": "2026-11-29T10:00:00Z", "updated_at": "2026-11-29T10:00:00Z",
            "content": posted,
        }]);
        fs::write(root.path().join("timeline.json"), timeline.to_string()).unwrap();
        fs::write(
            root.path().join("get-APP-12.json"),
            r#"{"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "assignee_type": "member", "assignee_id": "kim", "description": "Show why the sign-in failed.", "status": "todo", "project_id": "project-3"}"#,
        )
        .unwrap();

        let told = tools.post_plan("1. Add the form.", &[], None).unwrap();
        assert!(
            told.starts_with("Posted plan revision 2 on APP-12."),
            "{told}"
        );
        let reposted = fs::read_to_string(root.path().join("comment.md")).unwrap();
        assert!(
            reposted.ends_with(
                "\n#### 리비전 1에서 바뀐 것\n\n- 이슈 설명이 바뀌었습니다. 이 리비전은 지금의 설명에 답합니다.\n"
            ),
            "{reposted}"
        );
    }

    #[test]
    fn a_step_commits_under_a_plan_only_once_another_member_approved_it() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(
            root.path(),
            "version = 0\n[approval]\nplan = \"another_member\"\n",
        );
        tools.post_plan("1. Add the form.", &[], None).unwrap();
        let posted = fs::read_to_string(root.path().join("comment.md")).unwrap();
        let entry = |kind: &str, id: &str, by: &str, minute: u32| {
            let mut entry = serde_json::json!({
                "type": kind, "id": id, "actor_type": "member", "actor_id": by,
                "actor_name": by.to_uppercase(), "created_at": format!("2026-11-29T10:{minute:02}:00Z"),
            });
            if kind == "comment" {
                entry["content"] = posted.clone().into();
                entry["updated_at"] = entry["created_at"].clone();
                entry["author_type"] = "member".into();
                entry["author_id"] = by.into();
            }
            entry
        };
        let moved = |by: &str, from: &str, to: &str, minute: u32| {
            let mut entry = entry("activity", &format!("move-{minute}"), by, minute);
            entry["action"] = "status_changed".into();
            entry["details"] = serde_json::json!({"from": from, "to": to});
            entry
        };
        let write_timeline = |entries: Vec<serde_json::Value>| {
            let comments: Vec<&serde_json::Value> = entries
                .iter()
                .filter(|entry| entry["type"] == "comment")
                .collect();
            fs::write(
                root.path().join("comments-since.json"),
                serde_json::to_string(&comments).unwrap(),
            )
            .unwrap();
            fs::write(
                root.path().join("timeline.json"),
                serde_json::Value::from(entries).to_string(),
            )
            .unwrap();
        };
        write_timeline(vec![
            entry("comment", "comment-1", "kim", 1),
            moved("kim", "todo", "backlog", 2),
            moved("kim", "backlog", "todo", 3),
        ]);
        fs::write(work.join("form.txt"), "form").unwrap();
        let refused = tools
            .finish_step("Add the form", "", &[], None)
            .unwrap_err();
        assert!(
            matches!(
                &refused,
                StepError::NotApproved {
                    reason: Unapproved::ByWriter { number: 1 },
                    in_run: false,
                    ..
                }
            ),
            "{refused}"
        );
        assert_eq!(
            git(&work, &["rev-list", "--count", "origin/main..HEAD"]),
            "0\n"
        );

        write_timeline(vec![
            entry("comment", "comment-1", "kim", 1),
            moved("kim", "todo", "backlog", 2),
            moved("lee", "backlog", "todo", 3),
        ]);
        tools.finish_step("Add the form", "", &[], None).unwrap();
        assert_eq!(
            git(&work, &["log", "-1", "--format=%(trailers:only,unfold)"]),
            "Steprail-Issue: issue-9\nSteprail-Issue-Key: APP-12\nSteprail-Plan-Revision: comment-1\nSteprail-Plan-Revision-Number: 1\nSteprail-Approved-By: LEE <lee>\nSteprail-Approved-At: 2026-11-29T10:03:00Z\nSteprail-Approval: move-3\n\n"
        );
        assert!(
            fs::read_to_string(root.path().join("comment.md"))
                .unwrap()
                .contains("- 플랜: 리비전 1, 승인한 사람 LEE\n")
        );
    }

    #[test]
    fn a_local_session_is_shown_each_new_comment_once_at_a_step_boundary_and_a_run_none() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        let comment = |id: &str, minute: u32, content: &str| {
            let at = format!("2026-12-04T10:{minute:02}:00Z");
            serde_json::json!({
                "type": "comment", "id": id, "actor_type": "member", "actor_id": "lee", "author_type": "member", "author_id": "lee",
                "actor_name": "LEE", "author_type": "member", "author_id": "lee",
                "created_at": at, "updated_at": at, "content": content,
            })
        };
        let report = |kind: &str| format!("Reported.\n\n{}", marker::block(kind, "version=0"));
        let write = |file: &str, entries: &[serde_json::Value]| {
            fs::write(
                root.path().join(file),
                serde_json::Value::from(entries.to_vec()).to_string(),
            )
            .unwrap();
        };
        let mut deleted = comment("comment-4", 3, "");
        deleted["deleted_at"] = "2026-12-04T10:04:00Z".into();
        let mut timeline = vec![
            comment("comment-1", 0, "Said before the last report."),
            comment("comment-2", 1, &report(step_report::KIND)),
            comment("comment-3", 2, "Leave form.txt to APP-13."),
            deleted,
        ];
        write("timeline.json", &timeline);
        timeline.extend([
            comment("comment-5", 4, &report(plan_revision::KIND)),
            comment("comment-6", 5, "Keep the label too."),
        ]);

        let told = tools
            .at_step_boundary(|_| {
                write("timeline.json", &timeline);
                Ok("Posted plan revision 2 on APP-12.".to_owned())
            })
            .unwrap();
        let shown = |text: &str| told.find(text);
        assert!(
            told.starts_with("Posted plan revision 2 on APP-12.\n\nNew comments on APP-12")
                && shown("Leave form.txt to APP-13.") < shown("Keep the label too.")
                && shown("Leave form.txt to APP-13.").is_some()
                && shown("Said before").is_none()
                && shown("Reported.").is_none()
                && shown("comment-4").is_none(),
            "{told}"
        );
        assert_eq!(
            tools.at_step_boundary(|_| Err(StepError::NothingChanged)),
            Err(StepError::NothingChanged.to_string())
        );
        let reopened = StepTools::new(
            Git::discover(&work).unwrap(),
            Multica::new(root.path().join("multica")),
            None,
        );
        assert_eq!(
            reopened.at_step_boundary(|_| Ok("Posted.".to_owned())),
            Ok("Posted.".to_owned()),
            "a session opened again showed what the checkout had read"
        );

        let answer = comment("comment-7", 6, "Answered on the thread.");
        timeline.push(answer.clone());
        write("timeline.json", &timeline);
        write("comments.json", &[answer]);
        assert!(
            tools
                .open_issue(None, None)
                .unwrap()
                .contains("Answered on the thread.")
        );
        assert_eq!(
            tools.at_step_boundary(|_| Ok("Posted.".to_owned())),
            Ok("Posted.".to_owned())
        );

        fs::write(root.path().join("timeline.json"), "not json").unwrap();
        let unread = tools
            .at_step_boundary(|_| Ok("Posted.".to_owned()))
            .unwrap();
        assert!(
            unread.starts_with("Posted.\n\nThe issue's new comments could not be read: ")
                && unread.contains(" could not be read: "),
            "{unread}"
        );
        git(&work, &["switch", "--quiet", "--create", "elsewhere"]);
        assert_eq!(
            tools.at_step_boundary(|_| Err(StepError::NotLinked)),
            Err(StepError::NotLinked.to_string())
        );
    }

    #[test]
    fn open_issue_shows_every_new_comment_beyond_the_recent_threads_and_marks_read_only_those() {
        let root = tempfile::tempdir().unwrap();
        let (_work, tools) = checkout(root.path(), "version = 0\n");
        let write = |file: &str, entries: &[serde_json::Value]| {
            fs::write(
                root.path().join(file),
                serde_json::Value::from(entries.to_vec()).to_string(),
            )
            .unwrap();
        };
        let report = format!(
            "Reported.\n\n{}",
            marker::block(step_report::KIND, "version=0")
        );
        let reported = listed_comment("comment-1", 0, None, &report);
        let old_thread = listed_comment("comment-2", 1, None, "Keep the old form for now.");
        let recent = listed_comment("comment-3", 2, None, "Looks fine.");
        write(
            "timeline.json",
            &[reported.clone(), old_thread, recent.clone()],
        );
        write("comments.json", &[recent]);

        let opened = tools.open_issue(None, None).unwrap();
        let (context, new) = opened.split_once("New comments on APP-12").unwrap();
        assert!(
            new.contains("Keep the old form for now.")
                && new.contains("Looks fine.")
                && !context.contains("Looks fine."),
            "{opened}"
        );

        let later = listed_comment("comment-4", 3, None, "Stop before the push.");
        let timeline = [
            reported,
            listed_comment("comment-2", 1, None, "Keep the old form for now."),
            listed_comment("comment-3", 2, None, "Looks fine."),
            later,
        ];
        write("timeline.json", &timeline);
        let told = tools
            .at_step_boundary(|_| Ok("Posted.".to_owned()))
            .unwrap();
        assert!(
            told.contains("Stop before the push.")
                && !told.contains("Keep the old form")
                && !told.contains("Looks fine."),
            "{told}"
        );
    }

    /// A comment of the timeline and comment listing fake `multica` gives, by `author`, written at
    /// minute `minute` past ten, replying to `parent` when given.
    fn listed_comment(
        id: &str,
        minute: u32,
        parent: Option<&str>,
        content: &str,
    ) -> serde_json::Value {
        let at = format!("2026-12-04T10:{minute:02}:00Z");
        serde_json::json!({
            "type": "comment", "id": id, "actor_type": "member", "actor_id": "lee", "author_type": "member", "author_id": "lee", "actor_name": "LEE",
            "author_type": "member", "author_id": "lee", "parent_id": parent,
            "created_at": at, "updated_at": at, "content": content,
        })
    }

    #[test]
    fn asking_another_issue_posts_there_records_here_and_shows_each_answer_once() {
        let root = tempfile::tempdir().unwrap();
        let (_work, tools) = checkout(root.path(), "version = 0\n");
        assert!(matches!(
            tools.ask_issue("APP-12", "Which field?"),
            Err(StepError::Ask(AskError::Itself(_)))
        ));

        let said = tools
            .ask_issue("APP-7", "Which field does the sign-in API expect?")
            .unwrap();
        assert!(
            said.starts_with(
                "Asked APP-7 in comment comment-2 and recorded the question on APP-12."
            ),
            "{said}"
        );
        let asked = fs::read_to_string(root.path().join("comment-issue-7.md")).unwrap();
        assert!(
            asked.starts_with(
                "APP-12의 작업에서 이 이슈에 묻습니다.\n\n> **답:** 이 댓글에 답글로 답합니다."
            ) && asked.contains("Which field does the sign-in API expect?")
                && asked.ends_with("question version=0 issue=issue-9\n```\n"),
            "{asked}"
        );
        let record = fs::read_to_string(root.path().join("comment.md")).unwrap();
        assert!(
            record.starts_with("/note APP-7에 물었습니다.\n\n> Which field")
                && record.contains("asked version=0 issue=issue-7 key=APP-7 comment=comment-2"),
            "{record}"
        );
        assert!(
            fs::read_to_string(root.path().join("comment-args"))
                .unwrap()
                .contains("--idempotency-key")
        );

        let write = |file: &str, entries: &[serde_json::Value]| {
            fs::write(
                root.path().join(file),
                serde_json::Value::from(entries.to_vec()).to_string(),
            )
            .unwrap();
        };
        write(
            "timeline.json",
            &[listed_comment("comment-1", 1, None, &record)],
        );
        write(
            "thread-comment-2.json",
            &[
                listed_comment("comment-2", 1, None, &asked),
                listed_comment("comment-3", 2, Some("comment-2"), "Use the email field."),
            ],
        );
        let told = tools
            .at_step_boundary(|_| Ok("Posted.".to_owned()))
            .unwrap();
        assert!(
            told.contains("- comment-3 by LEE at 2026-12-04T10:02:00Z, answering the question comment-2 asked on APP-7:\n  Use the email field.")
                && !told.contains("물었습니다"),
            "{told}"
        );
        assert_eq!(
            tools.at_step_boundary(|_| Ok("Posted.".to_owned())),
            Ok("Posted.".to_owned())
        );

        fs::remove_file(root.path().join("thread-comment-2.json")).unwrap();
        assert_eq!(
            tools.at_step_boundary(|_| Ok("Posted.".to_owned())),
            Ok("Posted.".to_owned())
        );
        write(
            "thread-comment-2.json",
            &[listed_comment("comment-4", 3, Some("comment-2"), "Late.")],
        );
        assert_eq!(
            tools.at_step_boundary(|_| Ok("Posted.".to_owned())),
            Ok("Posted.".to_owned()),
            "a deleted question was read again"
        );
    }

    #[test]
    fn only_the_assignee_or_a_member_of_its_squad_writes_an_unfinished_issue_s_branch() {
        let root = tempfile::tempdir().unwrap();
        let issue_file = root.path().join("get-APP-12.json");
        let reassigned = root.path().join("reassigned.json");
        let (work, tools) = checkout(
            root.path(),
            &format!(
                "version = 0\n[[checks]]\nname = \"handover\"\nrun = \"test ! -e {moved} || cp {moved} {issue}\"\n",
                moved = reassigned.display(),
                issue = issue_file.display()
            ),
        );
        let issue = |status: &str, kind: &str, id: &str| {
            serde_json::json!({"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "description": null,
                "status": status, "project_id": "project-3", "assignee_type": kind, "assignee_id": id,
                "metadata": {"steprail.branch": "steprail/APP-12"}})
            .to_string()
        };
        let assign = |status: &str, kind: &str, id: &str| {
            fs::write(&issue_file, issue(status, kind, id)).unwrap();
        };
        fs::write(
            root.path().join("squad.json"),
            r#"{"id": "squad-1", "name": "Web", "leader_id": "agent-1"}"#,
        )
        .unwrap();
        let members =
            |members: &str| fs::write(root.path().join("squad-members.json"), members).unwrap();
        members(r#"[{"member_type": "agent", "member_id": "agent-2", "role": "member"}]"#);
        fs::write(work.join("sign-in.txt"), "form").unwrap();
        let committed = || git(&work, &["rev-list", "--count", "origin/main..HEAD"]);

        for (status, kind, id, told) in [
            (
                "todo",
                "agent",
                "agent-1",
                "APP-12 is assigned to the agent agent-1",
            ),
            (
                "todo",
                "member",
                "lee",
                "APP-12 is assigned to the member LEE",
            ),
            (
                "todo",
                "squad",
                "squad-1",
                "the signed-in member is not a member of",
            ),
            (
                "cancelled",
                "member",
                "kim",
                "APP-12 is `cancelled`, which is not a status of unfinished work",
            ),
        ] {
            assign(status, kind, id);
            let opened = tools.open_issue(None, None).unwrap();
            assert!(opened.contains(told), "{opened}");
            let refused = tools.finish_step("Add sign-in", "", &[], None).unwrap_err();
            assert!(refused.to_string().contains(told), "{refused}");
        }
        assert_eq!(committed(), "0\n");

        members(r#"[{"member_type": "member", "member_id": "kim", "role": "member"}]"#);
        assign("in_progress", "squad", "squad-1");
        assert!(
            !tools
                .open_issue(None, None)
                .unwrap()
                .contains("only its assignee")
        );
        tools.finish_step("Add sign-in", "", &[], None).unwrap();
        assert_eq!(committed(), "1\n");

        assign("in_progress", "member", "kim");
        fs::write(&reassigned, issue("in_progress", "agent", "agent-1")).unwrap();
        fs::write(work.join("sign-in.txt"), "form and label").unwrap();
        let Err(StepError::NotWriter { barred, .. }) =
            tools.finish_step("Add the label", "", &[], None)
        else {
            panic!("a step committed after its issue was reassigned while its checks ran");
        };
        assert_eq!(
            barred,
            Barred::AssignedElsewhere(steprail_multica::Assignee::Agent(
                steprail_multica::AgentId::from("agent-1")
            ))
        );
        assert_eq!(committed(), "1\n");
    }

    #[test]
    fn a_run_is_shown_no_comment_of_its_issue_at_a_step_boundary() {
        let root = tempfile::tempdir().unwrap();
        let (work, _) = checkout(root.path(), "version = 0\n");
        fs::write(
            root.path().join("timeline.json"),
            r#"[{"type": "comment", "id": "comment-1", "actor_type": "member", "actor_id": "lee", "author_type": "member", "author_id": "lee", "created_at": "2026-12-04T10:00:00Z", "updated_at": "2026-12-04T10:00:00Z", "content": "Keep the label too."}]"#,
        )
        .unwrap();
        fs::write(
            root.path().join("tasks.json"),
            r#"[{"id": "run-1", "issue_id": "issue-9", "trigger_comment_id": null, "status": "running"}]"#,
        )
        .unwrap();
        fs::write(root.path().join("assigned-to-agent"), "").unwrap();
        let run = StepTools::new(
            Git::discover(&work).unwrap(),
            Multica::new(root.path().join("multica")),
            Some(RunContext {
                run: RunId::from("run-1"),
                agent: steprail_multica::AgentId::from("agent-1"),
            }),
        );
        assert_eq!(
            run.at_step_boundary(|_| Ok("Posted.".to_owned())),
            Ok("Posted.".to_owned())
        );

        run.ask_issue("APP-7", "Which field?").unwrap();
        fs::write(
            root.path().join("thread-comment-2.json"),
            serde_json::json!([listed_comment(
                "comment-5",
                3,
                Some("comment-2"),
                "Use the email field."
            )])
            .to_string(),
        )
        .unwrap();
        let told = run.at_step_boundary(|_| Ok("Posted.".to_owned())).unwrap();
        assert!(
            told.starts_with("Posted.\n\nNew replies to the questions this run asked")
                && told.contains("Use the email field.")
                && !told.contains("Keep the label too."),
            "{told}"
        );
        assert_eq!(
            run.at_step_boundary(|_| Ok("Posted.".to_owned())),
            Ok("Posted.".to_owned())
        );
    }

    #[test]
    fn the_work_in_flight_puts_overlapping_branches_first_and_the_step_report_names_them() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        let theirs = root.path().join("theirs");
        git(
            root.path(),
            &[
                "clone",
                "--quiet",
                root.path().join("remote.git").to_str().unwrap(),
                "theirs",
            ],
        );
        git(&theirs, &["switch", "--quiet", "--create", "worktree-form"]);
        fs::write(theirs.join("form.txt"), "their form").unwrap();
        git(&theirs, &["add", "form.txt"]);
        git(
            &theirs,
            &[
                "-c",
                "user.name=Lee",
                "-c",
                "user.email=lee@example.com",
                "commit",
                "--quiet",
                "--message",
                "their step",
            ],
        );
        git(&theirs, &["push", "--quiet", "origin", "worktree-form"]);
        git(
            &theirs,
            &["push", "--quiet", "origin", "worktree-form:steprail/APP-9"],
        );
        let issue = |id: &str, key: &str, status: &str, priority: &str, branch: Option<&str>| {
            let mut issue = serde_json::json!({"id": id, "identifier": key, "number": number_of(key), "title": key, "status": status, "priority": priority, "project_id": "project-3"});
            if let Some(branch) = branch {
                issue["metadata"] = serde_json::json!({"steprail.branch": branch});
            }
            issue
        };
        let issues = serde_json::json!({"issues": [
            issue("issue-8", "APP-9", "todo", "urgent", None),
            issue("issue-9", "APP-12", "in_progress", "none", Some("steprail/APP-12")),
            issue("issue-7", "APP-7", "in_progress", "low", Some("worktree-form")),
            issue("issue-10", "APP-10", "todo", "none", Some("steprail/APP-10")),
            serde_json::json!({"id": "issue-11", "identifier": "APP-11", "number": 11, "title": "APP-11", "status": "todo", "priority": "none", "project_id": "project-3", "metadata": {"steprail.branch": "worktree-form", "steprail.repository": "example.com/acme/other",
                "steprail.snapshot": serde_json::json!({"checkout": "c1", "published_at": "2026-12-04T10:00:00Z", "valid_until": "2999-01-01T00:00:00Z",
                    "base": "a".repeat(40), "scopes": {}, "paths": ["form.txt"], "paths_total": 1}).to_string()}}),
        ], "has_more": false});
        fs::write(root.path().join("issues.json"), issues.to_string()).unwrap();

        fs::write(work.join("form.txt"), "my form").unwrap();
        let listed = tools.work_in_flight(InFlightScope::Project, &[]).unwrap();
        assert!(matches!(
            tools.work_in_flight(InFlightScope::Project, &["project-3".to_owned()]),
            Err(StepError::ProjectsOutsideWorkspace)
        ));
        let (seven, nine) = (
            listed.find("- APP-7 ").unwrap(),
            listed.find("- APP-9 ").unwrap(),
        );
        assert!(seven < nine && !listed.contains("- APP-12 "), "{listed}");
        assert!(
            listed.find("- APP-10 ").unwrap() < nine,
            "an issue not started that records no branch comes after one that does, whatever their priorities: {listed}"
        );
        assert!(
            listed.contains("This checkout changed the same paths: `form.txt`")
                && listed.contains("- APP-9 ")
                && listed.contains("It records no branch yet")
                && listed.contains("Its branch `steprail/APP-10` is not pushed")
                && listed.contains("Its branch `worktree-form` changed 1 paths: `form.txt`")
                && listed.contains("It records its branch in another repository, `example.com/acme/other`, so its paths are not compared"),
            "{listed}"
        );
        assert_eq!(
            listed
                .matches("This checkout changed the same paths")
                .count(),
            1,
            "a branch no issue records, or another repository's snapshot, was compared: {listed}"
        );

        let told = tools.finish_step("Add the form", "", &[], None).unwrap();
        assert!(
            told.contains("the work of APP-7, pushed or published, changed too"),
            "{told}"
        );
        let report = fs::read_to_string(root.path().join("comment.md")).unwrap();
        assert!(
            report.contains("> **확인할 것:** 함께 바꾼 경로가 있는 진행 중인 다른 이슈: APP-7.\n")
                && report.contains("#### 겹침\n\nAPP-7\n\n<details>\n<summary>함께 바꾼 경로 1개</summary>\n\n- `form.txt`\n\n</details>\n\n\n무엇을 바꿨는지 알 수 없는 이슈가 있습니다.\n\n- 브랜치를 기록하지 않은 이슈 1개: APP-9\n- 브랜치를 push하지도 게시하지도 않은 이슈 1개: APP-10\n"),
            "{report}"
        );
    }

    #[test]
    fn every_overlapping_issue_is_shown_however_many_there_are() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        let theirs = root.path().join("theirs");
        git(
            root.path(),
            &[
                "clone",
                "--quiet",
                root.path().join("remote.git").to_str().unwrap(),
                "theirs",
            ],
        );
        let keys: Vec<String> = (100..121).map(|number| format!("APP-{number}")).collect();
        for key in &keys {
            git(
                &theirs,
                &[
                    "switch",
                    "--quiet",
                    "--create",
                    &format!("steprail/{key}"),
                    "main",
                ],
            );
            fs::write(theirs.join("form.txt"), key).unwrap();
            git(&theirs, &["add", "form.txt"]);
            git(
                &theirs,
                &[
                    "-c",
                    "user.name=Lee",
                    "-c",
                    "user.email=lee@example.com",
                    "commit",
                    "--quiet",
                    "--message",
                    key,
                ],
            );
        }
        git(&theirs, &["push", "--quiet", "origin", "--all"]);
        let mut listed: Vec<serde_json::Value> = keys
            .iter()
            .map(|key| serde_json::json!({"id": format!("id-{key}"), "identifier": key, "number": number_of(key), "title": key, "status": "todo", "project_id": "project-3", "metadata": {"steprail.branch": format!("steprail/{key}")}}))
            .collect();
        listed.push(serde_json::json!({"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "assignee_type": "member", "assignee_id": "kim", "status": "in_progress", "project_id": "project-3"}));
        fs::write(
            root.path().join("issues.json"),
            serde_json::json!({"issues": listed, "has_more": false}).to_string(),
        )
        .unwrap();

        fs::write(work.join("form.txt"), "my form").unwrap();
        let described = tools.work_in_flight(InFlightScope::Project, &[]).unwrap();
        assert!(
            described.starts_with("21 other unfinished issues"),
            "{described}"
        );
        let unreportable = "요".repeat(COMMENT_MAX_CHARS - step_report::REPORT_ROOM);
        assert!(matches!(
            tools.finish_step("Add the form", &unreportable, &[], None),
            Err(StepError::Summary { most, .. })
                if most == COMMENT_MAX_CHARS - step_report::REPORT_ROOM
        ));
        assert_eq!(
            git(&work, &["rev-list", "--count", "origin/main..HEAD"]),
            "0\n",
            "a step whose report cannot be posted is not committed"
        );
        tools.finish_step("Add the form", "", &[], None).unwrap();
        let report = fs::read_to_string(root.path().join("comment.md")).unwrap();
        for key in &keys {
            assert!(
                described.contains(&format!("- {key} ")),
                "{key}: {described}"
            );
            assert!(
                report.contains(&format!("{key}\n\n<details>")),
                "{key}: {report}"
            );
        }
    }

    #[test]
    fn the_work_in_flight_shows_the_issues_outside_the_project_a_blocker_ties_to_this_one() {
        let root = tempfile::tempdir().unwrap();
        let (_, tools) = checkout(root.path(), "version = 0\n");
        let write = |name: &str, value: &serde_json::Value| {
            fs::write(root.path().join(name), value.to_string()).unwrap();
        };
        let tie = |id: &str, key: &str, title: &str, closed: bool| serde_json::json!({"id": id, "identifier": key, "title": title, "status": "todo", "via": "manual", "closed": closed});
        let listed = |id: &str, key: &str| serde_json::json!({"id": id, "identifier": key, "number": number_of(key), "title": key, "status": "todo", "project_id": "project-3"});
        write(
            "issues.json",
            &serde_json::json!({"issues": [listed("issue-7", "APP-7"), listed("issue-9", "APP-12")], "has_more": false}),
        );
        write(
            "get-APP-12.json",
            &serde_json::json!({"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "assignee_type": "member", "assignee_id": "kim", "status": "todo", "project_id": "project-3",
                "blocked_by": [tie("issue-7", "APP-7", "Form", false), tie("issue-30", "API-2", "Accounts API", false), tie("issue-31", "API-1", "Old API", true), tie("issue-50", "APP-30", "Moved in", false)],
                "blocking": [tie("issue-40", "WEB-3", "Login page", false), tie("issue-41", "WEB-9", "Gone", false), tie("issue-42", "WEB-1", "Old page", true)]}),
        );
        write(
            "get-issue-30.json",
            &serde_json::json!({"id": "issue-30", "identifier": "API-2", "number": 2, "title": "Accounts API", "status": "in_progress", "priority": "high",
                "assignee_type": "agent", "assignee_id": "agent-1", "project_id": "project-5"}),
        );
        write(
            "get-issue-50.json",
            &serde_json::json!({"id": "issue-50", "identifier": "APP-30", "number": 30, "title": "Moved in", "status": "todo", "project_id": "project-3"}),
        );
        write(
            "get-issue-40.json",
            &serde_json::json!({"id": "issue-40", "identifier": "WEB-3", "number": 3, "title": "Login page", "status": "todo", "project_id": null}),
        );

        let listed = tools.work_in_flight(InFlightScope::Project, &[]).unwrap();
        assert!(
            listed.contains("\nThis issue waits on:\n\n- API-2 \"Accounts API\": `in_progress`, priority high, assigned to an agent. In project `project-5`.\n  It has no plan revision.\n")
                && listed.contains("\nWaiting on this issue:\n\n- WEB-3 \"Login page\": `todo`, priority none, assigned to nobody. In no project.\n  It has no plan revision.\n\n- WEB-9 \"Gone\" could not be read: ")
                && listed.matches("- APP-7 ").count() == 1
                && !listed.contains("API-1")
                && !listed.contains("WEB-1")
                && !listed.contains("APP-30"),
            "{listed}"
        );

        fs::remove_file(root.path().join("get-APP-12.json")).unwrap();
        let listed = tools.work_in_flight(InFlightScope::Project, &[]).unwrap();
        assert!(
            listed.contains("\nMultica shows no unfinished issue outside this issue's project that it waits on.\n\nMultica did not say which issues wait on this one, so they are not shown.\n"),
            "{listed}"
        );

        write(
            "get-APP-12.json",
            &serde_json::json!({"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "assignee_type": "member", "assignee_id": "kim", "status": "todo", "project_id": null,
                "blocked_by": [tie("issue-40", "WEB-3", "Login page", false)], "blocking": []}),
        );
        let listed = tools.work_in_flight(InFlightScope::Project, &[]).unwrap();
        assert!(
            listed.starts_with("No other issue of this issue's project, or recording this checkout's repository, is unfinished.\n\nOutside this issue's project, a blocker ties it to these unfinished issues.")
                && listed.contains("This issue waits on:\n\n- WEB-3 \"Login page\": `todo`, priority none, assigned to nobody. In no project.\n")
                && listed.ends_with("\nMultica shows no unfinished issue outside this issue's project waiting on it.\n"),
            "{listed}"
        );
    }

    #[test]
    fn the_work_in_flight_counts_what_other_checkouts_published_while_it_holds() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        let publishing = |id: &str, key: &str, valid_until: &str| {
            let snapshot = serde_json::json!({
                "checkout": "c1", "published_at": "2026-12-04T10:00:00Z", "valid_until": valid_until,
                "base": "a".repeat(40), "scopes": {"api:orders": "2026-12-04T09:00:00Z"},
                "paths": ["form.txt", "x.txt"], "paths_total": 2,
            });
            serde_json::json!({"id": id, "identifier": key, "number": number_of(key), "title": key, "status": "in_progress", "priority": "none", "project_id": "project-3",
                "metadata": {"steprail.branch": format!("steprail/{key}"), "steprail.snapshot": snapshot.to_string()}})
        };
        fs::write(
            root.path().join("issues.json"),
            serde_json::json!({"issues": [
                publishing("issue-20", "APP-20", "2999-01-01T00:00:00Z"),
                publishing("issue-21", "APP-21", "2000-01-01T00:00:00Z"),
                serde_json::json!({"id": "issue-22", "identifier": "APP-22", "number": 22, "title": "APP-22", "status": "todo", "priority": "none", "project_id": "project-3",
                    "metadata": {"steprail.branch": "steprail/APP-22", "steprail.snapshot": "{}"}}),
                serde_json::json!({"id": "issue-23", "identifier": "APP-23", "number": 23, "title": "APP-23", "status": "todo", "priority": "none", "project_id": "project-3",
                    "metadata": {"steprail.branch": "steprail/APP-23", "steprail.snapshot": serde_json::json!({
                        "checkout": "c3", "published_at": "2026-12-04T10:00:00Z", "valid_until": "2999-01-01T00:00:00Z",
                        "base": "a".repeat(40), "scopes": {}, "paths": [], "paths_total": 3, "paths_shown": "withheld",
                    }).to_string()}}),
            ], "has_more": false})
            .to_string(),
        )
        .unwrap();
        fs::write(work.join("form.txt"), "my form").unwrap();
        let ours = serde_json::json!({
            "checkout": "c2", "published_at": "2026-12-04T10:00:00Z", "valid_until": "2999-01-01T00:00:00Z",
            "base": "a".repeat(40), "scopes": {"api:orders": "2026-12-04T08:00:00Z"},
            "paths": ["form.txt"], "paths_total": 1,
        });
        fs::write(
            root.path().join("get-APP-12.json"),
            serde_json::json!({"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "assignee_type": "member", "assignee_id": "kim", "description": null, "status": "todo", "project_id": "project-3",
                "metadata": {"steprail.branch": "steprail/APP-12", "steprail.snapshot": ours.to_string()}})
            .to_string(),
        )
        .unwrap();

        let listed = tools.work_in_flight(InFlightScope::Project, &[]).unwrap();
        assert!(
            listed.contains("Its checkout published, until 2999-01-01T00:00:00Z, 2 changed paths: `form.txt`, `x.txt`\n  Its scopes: `api:orders` since 2026-12-04T09:00:00Z\n  This checkout changed the same paths: `form.txt`\n  This issue names the same scopes: `api:orders` (first named here 2026-12-04T08:00:00Z, there 2026-12-04T09:00:00Z)")
                && listed.matches("This issue names the same scopes").count() == 1
                && listed.contains("Its checkout's snapshot expired at 2000-01-01T00:00:00Z, so what it holds now is not known.")
                && listed.matches("This checkout changed the same paths").count() == 1
                && listed.contains("2999-01-01T00:00:00Z, 3 changed paths, which its repository's contract keeps out of snapshots\n"),
            "{listed}"
        );

        tools.finish_step("Add the form", "", &[], None).unwrap();
        let report = fs::read_to_string(root.path().join("comment.md")).unwrap();
        assert!(
            report.contains("함께 바꾼 경로가 있는 진행 중인 다른 이슈: APP-20.")
                && report.contains("- 게시가 만료되고 브랜치를 push하지 않은 이슈 1개: APP-21\n")
                && report.contains("- 브랜치나 스냅숏을 읽지 못한 이슈 1개: APP-22\n")
                && report.contains("- 브랜치를 push하지 않았고 게시에서 경로를 빼는 이슈 1개: APP-23\n")
                && !report.contains("push하지도 게시하지도")
                && report.contains("범위를 함께 내는 진행 중인 다른 이슈: APP-20.")
                && report.contains("\n#### 범위\n\n이 이슈가 내는 범위를 진행 중인 다른 이슈도 냅니다.\n\n- APP-20: `api:orders`\n")
                && !report.contains("- APP-21: "),
            "{report}"
        );
    }

    #[test]
    fn the_work_in_flight_gathers_the_issues_of_any_project_that_record_this_repository() {
        let root = tempfile::tempdir().unwrap();
        let (_work, tools) = checkout(root.path(), "version = 0\n");
        let remote = root.path().join("remote.git");
        let recording = |id: &str, key: &str, project: Option<&str>| {
            serde_json::json!({"id": id, "identifier": key, "number": number_of(key), "title": key, "status": "todo", "priority": "none", "project_id": project,
                "metadata": {"steprail.branch": format!("steprail/{key}"), "steprail.repository": remote.to_str().unwrap()}})
        };
        fs::write(
            root.path().join("same-repository.json"),
            serde_json::json!({"issues": [
                recording("issue-9", "APP-12", Some("project-3")),
                recording("issue-20", "WEB-4", Some("project-5")),
            ], "has_more": false})
            .to_string(),
        )
        .unwrap();
        let listed = tools.work_in_flight(InFlightScope::Project, &[]).unwrap();
        assert!(
            listed.starts_with("1 other unfinished issues of this issue's project or recording this checkout's repository")
                && listed.contains("- WEB-4 ")
                && listed.contains("It is in another project and records this checkout's repository.")
                && listed.contains("Its branch `steprail/WEB-4` is not pushed")
                && !listed.contains("- APP-12 "),
            "{listed}"
        );

        fs::write(
            root.path().join("get-APP-12.json"),
            serde_json::json!({"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "assignee_type": "member", "assignee_id": "kim", "status": "todo", "project_id": null}).to_string(),
        )
        .unwrap();
        let listed = tools.work_in_flight(InFlightScope::Project, &[]).unwrap();
        assert!(listed.contains("- WEB-4 "), "{listed}");
    }

    #[test]
    fn a_step_commit_keeps_its_trailers_whatever_its_summary_or_the_trailer_settings() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        git(&work, &["config", "trailer.ifexists", "replace"]);
        git(&work, &["config", "trailer.ifmissing", "doNothing"]);
        fs::write(work.join("form.txt"), "form").unwrap();
        tools
            .finish_step(
                "Add the form",
                "Adds the form.\n\nSteprail-Issue: forged\nSteprail-Approved-By: Boss <boss>",
                &[],
                None,
            )
            .unwrap();
        assert_eq!(
            git(&work, &["log", "-1", "--format=%(trailers:only,unfold)"]),
            "Steprail-Issue: issue-9\nSteprail-Issue-Key: APP-12\n\n"
        );
    }

    fn trailer(key: &str, value: &str) -> RepositoryTrailer {
        RepositoryTrailer {
            key: key.to_owned(),
            value: value.to_owned(),
        }
    }

    #[test]
    fn a_step_writes_the_trailers_the_repository_requires_after_its_own() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        let hooks = root.path().join("hooks");
        fs::create_dir(&hooks).unwrap();
        let hook = hooks.join("commit-msg");
        fs::write(
            &hook,
            "#!/bin/sh\ngit interpret-trailers --parse \"$1\" | grep -q '^Signed-off-by: ' || { echo 'Signed-off-by is missing' >&2; exit 1; }\n",
        )
        .unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
        git(
            &work,
            &["config", "core.hooksPath", hooks.to_str().unwrap()],
        );
        fs::write(work.join("form.txt"), "form").unwrap();

        let refused = tools
            .finish_step(
                "Add the form",
                "Adds the form.\n\nSigned-off-by: Someone <someone@example.com>",
                &[],
                None,
            )
            .unwrap_err();
        assert!(
            matches!(refused, StepError::CommitRefused(_))
                && refused.to_string().contains("Signed-off-by is missing"),
            "{refused}"
        );
        for (key, value) in [
            ("Signed off by", "Someone"),
            ("-by", "Someone"),
            ("steprail-approval", "forged"),
            ("Signed-off-by", "Someone\nSteprail-Issue: forged"),
            ("Signed-off-by", " "),
        ] {
            assert!(
                matches!(
                    tools.finish_step("Add the form", "", &[trailer(key, value)], None),
                    Err(StepError::Trailer { .. })
                ),
                "{key}: {value:?}"
            );
        }
        assert_eq!(
            git(&work, &["rev-list", "--count", "origin/main..HEAD"]),
            "0\n"
        );

        tools
            .finish_step(
                "Add the form",
                "Adds the form.",
                &[
                    trailer("Signed-off-by", "Someone <someone@example.com>"),
                    trailer("Co-authored-by", " Agent <agent@example.com> "),
                ],
                None,
            )
            .unwrap();
        assert_eq!(
            git(&work, &["log", "-1", "--format=%(trailers:only,unfold)"]),
            "Steprail-Issue: issue-9\nSteprail-Issue-Key: APP-12\nSigned-off-by: Someone <someone@example.com>\nCo-authored-by: Agent <agent@example.com>\n\n"
        );
    }

    /// What the fake `multica` was last asked to move APP-12 to, starting no run.
    const MOVED_TO_IN_PROGRESS: &str = "issue\nstatus\nissue-9\nin_progress\n--no-start\n";

    #[test]
    fn a_plan_without_approval_moves_a_local_session_s_issue_to_in_progress_and_a_run_s_nowhere() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        let told = tools.post_plan("1. Add the form.", &[], None).unwrap();
        assert!(
            told.contains("needs no approval") && told.ends_with(" Moved APP-12 to `in_progress`."),
            "{told}"
        );
        assert!(
            !fs::read_to_string(root.path().join("comment.md"))
                .unwrap()
                .contains("승인")
        );
        let moved = root.path().join("status-args");
        assert_eq!(fs::read_to_string(&moved).unwrap(), MOVED_TO_IN_PROGRESS);

        fs::remove_file(&moved).unwrap();
        fs::write(
            root.path().join("tasks.json"),
            r#"[{"id": "run-1", "issue_id": "issue-9", "trigger_comment_id": null, "status": "running"}]"#,
        )
        .unwrap();
        fs::write(root.path().join("assigned-to-agent"), "").unwrap();
        let run = StepTools::new(
            Git::discover(&work).unwrap(),
            Multica::new(root.path().join("multica")),
            Some(RunContext {
                run: RunId::from("run-1"),
                agent: steprail_multica::AgentId::from("agent-1"),
            }),
        );
        let told = run
            .post_plan("1. Add the form and its label.", &[], None)
            .unwrap();
        assert!(!told.contains("Moved"), "{told}");
        assert!(
            !moved.exists(),
            "a run's agent keeps its issue's status itself"
        );
    }

    fn relating(issue: &str, relation: Relation, note: &str) -> Relating {
        Relating {
            issue: issue.to_owned(),
            relation,
            note: note.to_owned(),
        }
    }

    #[test]
    fn a_duplicate_is_told_to_the_original_and_left_for_people_to_close() {
        let root = tempfile::tempdir().unwrap();
        let (_, tools) = checkout(root.path(), "version = 0\n");
        let told = tools
            .post_plan(
                "1. Add the form.",
                &[relating(
                    "APP-8",
                    Relation::Duplicates,
                    "Both add the sign-in form.",
                )],
                None,
            )
            .unwrap();
        assert!(
            told.contains("This plan names APP-8 as possibly the same work.")
                && told.contains("Ask the person whether to go on")
                && told.contains("Told APP-8 on its issue."),
            "{told}"
        );
        assert_eq!(
            fs::read_to_string(root.path().join("comment-issue-8.md")).unwrap(),
            "/note APP-12의 플랜이 이 이슈와 같은 일일 수 있다고 적었습니다.\n\n[APP-12](mention://issue/issue-9)의 플랜 리비전 1에 적힌 까닭입니다.\n\n> Both add the sign-in form.\n\n```steprail\nrelation version=0 issue=issue-9 revision=1 relation=duplicates\n```\n"
        );
        let posted = fs::read_to_string(root.path().join("comment.md")).unwrap();
        assert!(
            posted.starts_with("플랜을 올렸습니다(리비전 1). 다른 이슈와 같은 일일 수 있습니다.\n\n> **중복:** 이 이슈의 일은 APP-8의 일과 같을 수 있습니다. 같은 일이면 이슈 메뉴의 '중복으로 표시'를 쓰거나 다음 명령으로 이 이슈를 닫습니다: `multica issue status APP-12 cancelled --duplicate-of APP-8`\n\n### 플랜 리비전 1\n")
                && posted.contains(" related=APP-8:duplicates\n```\n"),
            "{posted}"
        );
        assert!(!root.path().join("update-args").exists());
        assert_eq!(
            fs::read_to_string(root.path().join("status-args")).unwrap(),
            MOVED_TO_IN_PROGRESS,
            "the issue is moved to work on, not closed"
        );
    }

    #[test]
    fn a_plan_records_each_relation_in_multica_once() {
        let root = tempfile::tempdir().unwrap();
        let (_, tools) = checkout(root.path(), "version = 0\n");
        let related = [
            relating("APP-7", Relation::DependsOn, "Needs the form's schema."),
            relating(
                "APP-8",
                Relation::ConflictsWith,
                "Both change\nthe sign-in page.",
            ),
        ];
        let told = tools.post_plan("1. Add the form.", &related, None).unwrap();
        assert!(
            told.contains("Made APP-12 wait on APP-7") && told.contains("Told APP-8"),
            "{told}"
        );
        assert_eq!(
            fs::read_to_string(root.path().join("update-args")).unwrap(),
            "issue\nupdate\nissue-9\n--blocked-by\nAPP-7\n"
        );
        assert_eq!(
            fs::read_to_string(root.path().join("comment-issue-8.md")).unwrap(),
            "/note APP-12의 플랜이 이 이슈와 충돌할 수 있다고 적었습니다.\n\n[APP-12](mention://issue/issue-9)의 플랜 리비전 1에 적힌 까닭입니다.\n\n> Both change the sign-in page.\n\n```steprail\nrelation version=0 issue=issue-9 revision=1 relation=conflicts_with\n```\n"
        );
        let posted = fs::read_to_string(root.path().join("comment.md")).unwrap();
        assert!(
            posted.contains(" related=APP-7:depends_on,APP-8:conflicts_with\n```\n"),
            "{posted}"
        );

        let told_other = fs::read_to_string(root.path().join("comment-issue-8.md")).unwrap();
        fs::write(root.path().join("timeline.json"), timeline_of(&[&posted])).unwrap();
        fs::write(
            root.path().join("timeline-issue-8.json"),
            timeline_of(&[&told_other]),
        )
        .unwrap();
        fs::write(
            root.path().join("get-APP-12.json"),
            waiting_on_app_7("todo").to_string(),
        )
        .unwrap();
        assert!(matches!(
            tools.post_plan("1. Add the form.", &related, None),
            Err(StepError::PlanUnchanged { number: 1 })
        ));
        fs::remove_file(root.path().join("update-args")).unwrap();
        fs::remove_file(root.path().join("comment-issue-8.md")).unwrap();
        let told = tools
            .post_plan("1. Add the form.", &related[1..], None)
            .unwrap();
        assert!(
            told.contains("no longer depends on APP-7")
                && told.contains("`multica issue update APP-12 --remove-blocked-by APP-7`")
                && !told.contains("Told"),
            "{told}"
        );
        assert!(!root.path().join("update-args").exists());
        assert!(!root.path().join("comment-issue-8.md").exists());
    }

    /// APP-12 in `status`, assigned to kim and waiting on APP-7, as `multica issue get` reads it.
    fn waiting_on_app_7(status: &str) -> serde_json::Value {
        serde_json::json!({
            "id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "status": status,
            "project_id": "project-3", "assignee_type": "member", "assignee_id": "kim",
            "blocked_by": [{"id": "issue-7", "identifier": "APP-7", "title": "Form", "status": "todo", "via": "manual", "closed": false}],
        })
    }

    #[test]
    fn the_same_plan_posted_again_finishes_what_its_revision_left_and_nothing_twice() {
        let root = tempfile::tempdir().unwrap();
        let (_, tools) = checkout(
            root.path(),
            "version = 0\n[approval]\nplan = \"another_member\"\n",
        );
        let related = [
            relating("APP-7", Relation::DependsOn, "Needs the form's schema."),
            relating("APP-8", Relation::ConflictsWith, "Both change the page."),
        ];
        tools.post_plan("1. Add the form.", &related, None).unwrap();
        let file = |name: &str| root.path().join(name);
        let posted = fs::read_to_string(file("comment.md")).unwrap();
        let told_other = fs::read_to_string(file("comment-issue-8.md")).unwrap();
        let effects = ["update-args", "comment-issue-8.md", "status-args"];
        for name in effects {
            fs::remove_file(file(name)).unwrap();
        }

        fs::write(file("timeline.json"), timeline_of(&[&posted])).unwrap();
        let told = tools.post_plan("1. Add the form.", &related, None).unwrap();
        assert!(
            told.starts_with("Plan revision 1 on APP-12 already holds this plan; finished what posting it left. Made APP-12 wait on APP-7")
                && told.contains(" Told APP-8 on its issue")
                && told.contains(" The issue is in backlog, awaiting approval"),
            "{told}"
        );
        assert_eq!(
            fs::read_to_string(file("update-args")).unwrap(),
            "issue\nupdate\nissue-9\n--blocked-by\nAPP-7\n"
        );
        assert_eq!(
            fs::read_to_string(file("comment-issue-8.md")).unwrap(),
            told_other
        );
        assert_eq!(
            fs::read_to_string(file("status-args")).unwrap(),
            "issue\nstatus\nissue-9\nbacklog\n"
        );
        for name in effects {
            fs::remove_file(file(name)).unwrap();
        }

        fs::write(file("timeline-issue-8.json"), timeline_of(&[&told_other])).unwrap();
        fs::write(
            file("get-APP-12.json"),
            waiting_on_app_7("backlog").to_string(),
        )
        .unwrap();
        assert!(matches!(
            tools.post_plan("1. Add the form.", &related, None),
            Err(StepError::PlanUnchanged { number: 1 })
        ));

        let mut timeline: serde_json::Value =
            serde_json::from_str(&timeline_of(&[&posted])).unwrap();
        fs::write(file("comments-since.json"), timeline.to_string()).unwrap();
        timeline.as_array_mut().unwrap().push(serde_json::json!({
            "type": "activity", "id": "move-5", "actor_type": "member", "actor_id": "lee",
            "actor_name": "Lee", "created_at": "2026-11-29T10:05:00Z",
            "action": "status_changed", "details": {"from": "backlog", "to": "todo"},
        }));
        fs::write(file("timeline.json"), timeline.to_string()).unwrap();
        fs::write(
            file("get-APP-12.json"),
            waiting_on_app_7("todo").to_string(),
        )
        .unwrap();
        assert!(matches!(
            tools.post_plan("1. Add the form.", &related, None),
            Err(StepError::PlanUnchanged { number: 1 })
        ));
        assert!(effects.iter().all(|name| !file(name).exists()));
    }

    #[test]
    fn a_relation_to_the_issue_itself_or_named_twice_is_refused_and_a_refused_blocker_is_told() {
        let root = tempfile::tempdir().unwrap();
        let (_, tools) = checkout(root.path(), "version = 0\n");
        assert!(matches!(
            tools.post_plan(
                "1. Add the form.",
                &[relating("APP-12", Relation::DependsOn, "Itself.")],
                None
            ),
            Err(StepError::RelatedToItself { .. })
        ));
        assert!(matches!(
            tools.post_plan(
                "1. Add the form.",
                &[
                    relating("APP-7", Relation::DependsOn, "Needs the schema."),
                    relating(" APP-7 ", Relation::ConflictsWith, "Changes the schema."),
                ],
                None
            ),
            Err(StepError::RelatedTwice { .. })
        ));
        assert!(!root.path().join("comment.md").exists());

        let told = tools
            .post_plan(
                "1. Add the form.",
                &[relating("APP-8", Relation::DependsOn, "Needs the page.")],
                None,
            )
            .unwrap();
        assert!(
            told.starts_with("Posted plan revision 1 on APP-12.")
                && told.contains("Could not make APP-12 wait on APP-8")
                && told.contains("a blocker would make a cycle"),
            "{told}"
        );
    }

    #[test]
    fn a_pull_request_opens_only_for_committed_work_that_passes_every_check() {
        let root = tempfile::tempdir().unwrap();
        let at = root.path().display();
        let (work, tools) = checkout(
            root.path(),
            &format!(
                r#"version = 0
[[checks]]
name = "e2e"
run = "test -e {at}/e2e-passes"
when = "pull_request"
[pull_request]
run = 'printf "%s %s %s\n" "$STEPRAIL_ISSUE_KEY" "$STEPRAIL_ISSUE_BRANCH" "$STEPRAIL_BASE_BRANCH" > {at}/pr-asked; echo https://example.com/app/pull/7'
"#
            ),
        );
        assert!(matches!(
            tools.open_pull_request("Add sign-in", "Adds the form."),
            Err(StepError::NothingToReview { .. })
        ));
        fs::write(work.join("form.txt"), "form").unwrap();
        assert!(matches!(
            tools.open_pull_request("Add sign-in", "Adds the form."),
            Err(StepError::UncommittedChanges)
        ));
        let revision = plan_revision::render(
            &Draft {
                key: &IssueKey::from("APP-12"),
                number: 1,
                requirements: &Requirements::of(""),
                sources: None,
                plan: "1. Add the form.",
                related: &[],
                approval: None,
            },
            None,
        );
        let timeline = serde_json::json!([{
            "type": "comment", "id": "comment-1", "actor_type": "member", "actor_id": "kim", "author_type": "member", "author_id": "kim",
            "created_at": "2026-11-29T10:00:00Z", "updated_at": "2026-11-29T10:00:00Z",
            "content": revision,
        }]);
        fs::write(root.path().join("timeline.json"), timeline.to_string()).unwrap();
        tools.finish_step("Add the form", "", &[], None).unwrap();
        let refused = tools
            .open_pull_request("Add sign-in", "Adds the form.")
            .unwrap_err();
        assert!(
            matches!(refused, StepError::PullRequestCheckFailed(_))
                && refused
                    .to_string()
                    .starts_with("No pull request was opened or updated: check `e2e` failed"),
            "{refused}"
        );
        assert!(!root.path().join("pr-asked").exists());

        fs::write(root.path().join("e2e-passes"), "").unwrap();
        let told = tools
            .open_pull_request("Add sign-in", "Adds the form.")
            .unwrap();
        assert!(
            told.starts_with(
                "The pull request https://example.com/app/pull/7 holds `steprail/APP-12` up to "
            ) && told.contains("Checks passed: e2e (")
                && told.ends_with("Posted it on APP-12. Moved APP-12 to `in_review`."),
            "{told}"
        );
        assert_eq!(
            fs::read_to_string(root.path().join("status-args")).unwrap(),
            "issue\nstatus\nissue-9\nin_review\n--no-start\n"
        );
        assert_eq!(
            fs::read_to_string(root.path().join("pr-asked")).unwrap(),
            "APP-12 steprail/APP-12 main\n"
        );
        let posted = fs::read_to_string(root.path().join("comment.md")).unwrap();
        assert!(
            posted.starts_with(
                "리뷰를 요청했습니다: Add sign-in\n\n> **리뷰:** [https://example.com/app/pull/7](https://example.com/app/pull/7)\n"
            ) && posted.contains("- 플랜: 리비전 1\n")
                && posted.contains(" | Add the form | 단계, 리비전 1 |\n")
                && posted.contains(
                    "\n```steprail\npull-request version=0 url=https://example.com/app/pull/7 head="
                ),
            "{posted}"
        );
    }

    #[test]
    fn a_contract_the_step_tools_cannot_read_is_neither_committed_nor_handed_over() {
        let root = tempfile::tempdir().unwrap();
        let at = root.path().display();
        let contract = format!(
            "version = 0\n[pull_request]\nrun = 'touch {at}/pr-asked; echo https://example.com/app/pull/7'\n"
        );
        let (work, tools) = checkout(root.path(), &contract);
        let unreadable = format!("{contract}[[checks]]\nname = \"lint\"\n");
        fs::write(work.join("steprail.toml"), &unreadable).unwrap();
        let refused = tools.finish_step("Add lint", "", &[], None).unwrap_err();
        assert!(
            matches!(
                refused,
                StepError::ContractRefused(UnreadableContract::Contract(_))
            ) && refused.to_string().contains(
                "Its format is the resource steprail://contracts/steprail-toml.v0.schema.json."
            ),
            "{refused}"
        );
        assert_eq!(
            git(&work, &["rev-list", "--count", "origin/main..HEAD"]),
            "0\n"
        );

        git(
            &work,
            &["commit", "--quiet", "--all", "--message", "by hand"],
        );
        assert!(matches!(
            tools.open_pull_request("Add lint", "Adds lint."),
            Err(StepError::PullRequestContractRefused(
                UnreadableContract::Contract(_)
            ))
        ));
        assert!(!root.path().join("pr-asked").exists());

        fs::write(
            work.join("steprail.toml"),
            format!("{unreadable}run = \"true\"\n"),
        )
        .unwrap();
        tools.finish_step("Add lint", "", &[], None).unwrap();
        tools.open_pull_request("Add lint", "Adds lint.").unwrap();
        assert!(root.path().join("pr-asked").exists());
    }

    #[test]
    fn a_repository_adopts_only_a_regular_contract_the_step_tools_can_read() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout_with(root.path(), &[("README.md", "app")]);
        let contract = work.join("steprail.toml");
        fs::write(
            root.path().join("netrc"),
            "machine example.com password s3cret\n",
        )
        .unwrap();
        for target in ["netrc", "nowhere"] {
            std::os::unix::fs::symlink(root.path().join(target), &contract).unwrap();
            let refused = tools
                .finish_step("Adopt Steprail", "", &[], None)
                .unwrap_err();
            assert!(
                matches!(
                    refused,
                    StepError::ContractRefused(UnreadableContract::NotRegular)
                ) && !refused.to_string().contains("s3cret"),
                "{refused}"
            );
            fs::remove_file(&contract).unwrap();
        }

        fs::write(&contract, "version = 1\n").unwrap();
        let refused = tools
            .finish_step("Adopt Steprail", "", &[], None)
            .unwrap_err()
            .to_string();
        assert!(
            refused.contains("install the Steprail that reads it")
                && !refused.contains("fix it first"),
            "{refused}"
        );
        fs::write(
            &contract,
            "version = 0\n[[checks]]\nname = \"lint\"\nrun = \"true\"\n",
        )
        .unwrap();
        tools.finish_step("Adopt Steprail", "", &[], None).unwrap();
        fs::remove_file(&contract).unwrap();
        tools.finish_step("Drop Steprail", "", &[], None).unwrap();
        assert_eq!(
            git(&work, &["rev-list", "--count", "origin/main..HEAD"]),
            "2\n"
        );
    }

    #[test]
    fn the_branch_a_project_pins_is_the_base_of_the_contract_and_the_pull_request() {
        let root = tempfile::tempdir().unwrap();
        let at = root.path().display();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        git(&work, &["switch", "--quiet", "--create", "develop", "main"]);
        fs::write(
            work.join("steprail.toml"),
            format!(
                "version = 0\n[pull_request]\nrun = 'printf \"%s\\n\" \"$STEPRAIL_BASE_BRANCH\" > {at}/pr-asked; echo https://example.com/app/pull/8'\n"
            ),
        )
        .unwrap();
        git(
            &work,
            &[
                "commit",
                "--quiet",
                "--all",
                "--message",
                "develop's contract",
            ],
        );
        git(&work, &["push", "--quiet", "origin", "develop"]);
        git(&work, &["update-ref", "-d", "refs/remotes/origin/develop"]);
        git(
            &work,
            &[
                "switch",
                "--quiet",
                "--force-create",
                "steprail/APP-12",
                "develop",
            ],
        );
        fs::write(
            root.path().join("resources.json"),
            r#"[{"resource_type": "github_repo", "resource_ref": {"url": "https://example.com/app.git", "ref": "develop"}}]"#,
        )
        .unwrap();

        let opened = tools.open_issue(None, None).unwrap();
        assert!(
            opened.contains("\nThe base branch is `develop`, the branch the issue's project pins its repository to.\n"),
            "{opened}"
        );
        fs::write(work.join("form.txt"), "form").unwrap();
        tools.finish_step("Add the form", "", &[], None).unwrap();
        let told = tools.open_pull_request("Add sign-in", "").unwrap();
        assert!(told.contains(" for `develop`."), "{told}");
        assert_eq!(
            fs::read_to_string(root.path().join("pr-asked")).unwrap(),
            "develop\n"
        );
    }

    #[test]
    fn a_pull_request_needs_the_contract_s_command() {
        let root = tempfile::tempdir().unwrap();
        let (_, tools) = checkout(root.path(), "version = 0\n");
        assert!(matches!(
            tools.open_pull_request("Add sign-in", ""),
            Err(StepError::NoPullRequestCommand { branch }) if branch == "steprail/APP-12"
        ));
        assert!(matches!(
            tools.open_pull_request(" \n", ""),
            Err(StepError::PullRequestTitle)
        ));
    }

    #[test]
    fn a_session_is_refused_while_another_holds_the_checkout() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        fs::write(work.join("sign-in.txt"), "form").unwrap();
        let other = fs::File::create(work.join(".git/steprail.lock")).unwrap();
        other.try_lock().unwrap();
        assert!(matches!(
            tools.finish_step("Add sign-in", "", &[], None),
            Err(StepError::CheckoutBusy)
        ));
        assert!(matches!(
            tools.post_plan("1. Add the form.", &[], None),
            Err(StepError::CheckoutBusy)
        ));
        drop(other);
        tools.finish_step("Add sign-in", "", &[], None).unwrap();
    }

    #[test]
    fn a_file_changed_while_the_checks_run_is_not_committed() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(
            root.path(),
            "version = 0\n[[checks]]\nname = \"late\"\nrun = \"echo late > late.txt\"\n",
        );
        fs::write(work.join("sign-in.txt"), "form").unwrap();
        assert!(matches!(
            tools.finish_step("Add sign-in", "", &[], None),
            Err(StepError::ChangedDuringChecks {
                what: "the files to commit"
            })
        ));
        assert_eq!(
            git(&work, &["rev-list", "--count", "origin/main..HEAD"]),
            "0\n"
        );
    }

    #[test]
    fn a_file_changed_while_the_issue_is_read_again_after_the_checks_is_not_committed() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        fs::write(work.join("sign-in.txt"), "form").unwrap();
        fs::write(
            root.path().join("edit-on-read"),
            work.join("late.txt").to_str().unwrap(),
        )
        .unwrap();
        assert!(matches!(
            tools.finish_step("Add sign-in", "", &[], None),
            Err(StepError::ChangedDuringChecks {
                what: "the files to commit"
            })
        ));
        assert_eq!(
            git(&work, &["rev-list", "--count", "origin/main..HEAD"]),
            "0\n"
        );
    }

    #[test]
    fn a_plan_revision_edited_while_the_checks_run_is_not_committed_under() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(
            root.path(),
            "version = 0\n[[checks]]\nname = \"edit\"\nrun = \"cp ../edited.json ../timeline.json\"\n",
        );
        tools.post_plan("1. Add the form.", &[], None).unwrap();
        let posted = fs::read_to_string(root.path().join("comment.md")).unwrap();
        let timeline = |updated_at: &str| {
            serde_json::json!([{
                "type": "comment", "id": "comment-1", "actor_type": "member", "actor_id": "u1", "author_type": "member", "author_id": "u1",
                "created_at": "2026-11-29T10:00:00Z", "updated_at": updated_at,
                "content": posted,
            }])
            .to_string()
        };
        fs::write(
            root.path().join("timeline.json"),
            timeline("2026-11-29T10:00:00Z"),
        )
        .unwrap();
        fs::write(
            root.path().join("edited.json"),
            timeline("2026-11-29T11:00:00Z"),
        )
        .unwrap();
        fs::write(work.join("sign-in.txt"), "form").unwrap();
        assert!(matches!(
            tools.finish_step("Add sign-in", "", &[], None),
            Err(StepError::ChangedDuringChecks {
                what: "the issue's latest plan revision or its approval"
            })
        ));
        assert_eq!(
            git(&work, &["rev-list", "--count", "origin/main..HEAD"]),
            "0\n"
        );
    }

    #[test]
    fn a_step_commits_only_after_its_checks_pass() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(
            root.path(),
            "version = 0\n[[checks]]\nname = \"tidy\"\nrun = \"! test -e untidy\"\n",
        );
        assert!(matches!(
            tools.finish_step("Add sign-in", "", &[], None),
            Err(StepError::NothingChanged)
        ));

        fs::write(work.join("untidy"), "x").unwrap();
        let Err(StepError::CheckFailed(failure)) = tools.finish_step("Add sign-in", "", &[], None)
        else {
            panic!("the step committed although its check failed");
        };
        assert_eq!(failure.name.as_ref(), "tidy");
        assert_eq!(
            git(&work, &["rev-list", "--count", "origin/main..HEAD"]),
            "0\n"
        );

        fs::remove_file(work.join("untidy")).unwrap();
        fs::write(work.join("sign-in.txt"), "form").unwrap();
        let told = tools
            .finish_step(
                "Add sign-in",
                "The form posts to the session endpoint.",
                &[],
                None,
            )
            .unwrap();
        assert!(told.contains("and pushed it."), "{told}");
        assert!(told.contains("Checks passed: tidy ("), "{told}");
        assert_eq!(
            git(&work, &["log", "-1", "--format=%s%n%n%b"]),
            "Add sign-in\n\nThe form posts to the session endpoint.\n\nSteprail-Issue: issue-9\nSteprail-Issue-Key: APP-12\n\n"
        );
        assert_eq!(
            git(&work, &["rev-parse", "origin/steprail/APP-12"]),
            git(&work, &["rev-parse", "HEAD"])
        );
        let report = fs::read_to_string(root.path().join("comment.md")).unwrap();
        assert!(
            report.starts_with("단계를 마쳤습니다: Add sign-in\n"),
            "{report}"
        );
        assert!(report.contains("\n| `tidy` | "), "{report}");
    }

    #[test]
    fn commits_made_outside_the_step_tools_are_reported() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        fs::write(work.join("one.txt"), "1").unwrap();
        tools.finish_step("One", "", &[], None).unwrap();

        fs::write(work.join("two.txt"), "2").unwrap();
        git(&work, &["add", "--all"]);
        git(&work, &["commit", "--quiet", "--message", "by hand"]);
        fs::write(work.join("three.txt"), "3").unwrap();
        let told = tools.finish_step("Three", "", &[], None).unwrap();
        assert!(
            told.contains("1 commit since the last step was made outside the step tools"),
            "{told}"
        );
        let report = fs::read_to_string(root.path().join("comment.md")).unwrap();
        assert!(
            report.contains("#### 검사\n\n저장소 계약이 선언한 검사가 없습니다.\n"),
            "{report}"
        );
        assert!(report.contains("커밋이 1개 있습니다."), "{report}");
        assert!(report.contains(" by hand\n"), "{report}");
    }

    /// A timeline holding `contents` as comments a member wrote, oldest first.
    fn timeline_of(contents: &[&str]) -> String {
        contents
            .iter()
            .enumerate()
            .map(|(at, content)| {
                serde_json::json!({
                    "type": "comment", "id": format!("comment-{}", at + 1),
                    "actor_type": "member", "actor_id": "u1",
                    "author_type": "member", "author_id": "u1",
                    "created_at": format!("2026-11-29T10:0{at}:00Z"),
                    "updated_at": format!("2026-11-29T10:0{at}:00Z"),
                    "content": content,
                })
            })
            .collect::<serde_json::Value>()
            .to_string()
    }

    #[test]
    fn a_step_whose_push_failed_is_pushed_once_called_again_and_not_reported_twice() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        let gone = root.path().join("gone.git");
        git(
            &work,
            &["config", "remote.origin.pushurl", gone.to_str().unwrap()],
        );
        fs::write(work.join("sign-in.txt"), "form").unwrap();
        let told = tools.finish_step("Add sign-in", "", &[], None).unwrap();
        assert!(told.contains("the push did not succeed"), "{told}");
        assert!(told.contains("call finish_step again"), "{told}");
        let report = fs::read_to_string(root.path().join("comment.md")).unwrap();
        fs::write(root.path().join("timeline.json"), timeline_of(&[&report])).unwrap();
        fs::remove_file(root.path().join("comment.md")).unwrap();

        git(&work, &["config", "--unset", "remote.origin.pushurl"]);
        let told = tools.finish_step("Add sign-in", "", &[], None).unwrap();
        let head = git(&work, &["rev-parse", "HEAD"]);
        assert_eq!(
            told,
            format!(
                "Pushed `steprail/APP-12` up to {}, which the remote lacked.",
                &head[..12]
            )
        );
        assert_eq!(git(&work, &["rev-parse", "origin/steprail/APP-12"]), head);
        assert!(!root.path().join("comment.md").exists());
        assert!(matches!(
            tools.finish_step("Add sign-in", "", &[], None),
            Err(StepError::NothingChanged)
        ));
    }

    fn comment_by_lee(id: &str, content: &str) -> String {
        serde_json::json!([{
            "type": "comment", "id": id, "actor_type": "member", "actor_id": "lee",
            "author_type": "member", "author_id": "lee",
            "created_at": "2026-12-05T10:00:00Z", "updated_at": "2026-12-05T10:00:00Z",
            "content": content,
        }])
        .to_string()
    }

    #[test]
    fn a_local_session_writes_only_once_it_was_shown_the_comments_that_came_in_and_a_run_regardless()
     {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(
            root.path(),
            "version = 0\n[[checks]]\nname = \"counted\"\nrun = \"echo run >> ../checks-run; cp ../during.json ../comments-since.json 2>/dev/null; true\"\n",
        );
        fs::write(
            root.path().join("during.json"),
            comment_by_lee("comment-7", "Hold the push: the endpoint is changing."),
        )
        .unwrap();
        fs::copy(
            root.path().join("during.json"),
            root.path().join("comments-since.json"),
        )
        .unwrap();
        assert!(matches!(
            tools.post_plan("1. Add the form.", &[], None),
            Err(StepError::NewCommentsFirst {
                tool: "post_plan",
                ..
            })
        ));
        assert!(!root.path().join("comment.md").exists());
        fs::write(work.join("form.txt"), "form").unwrap();
        let refused = tools
            .at_step_boundary(|tools| tools.finish_step("Add the form", "", &[], None))
            .unwrap_err();
        assert!(
            refused.contains(
                "APP-12 has new comments this checkout has not read, so finish_step wrote nothing"
            ) && refused.contains("the checks that passed do not run again")
                && refused.contains("Hold the push: the endpoint is changing."),
            "{refused}"
        );
        assert_eq!(
            git(&work, &["rev-list", "--count", "origin/main..HEAD"]),
            "0\n"
        );

        tools
            .at_step_boundary(|tools| tools.finish_step("Add the form", "", &[], None))
            .unwrap();
        assert_eq!(
            fs::read_to_string(root.path().join("checks-run")).unwrap(),
            "run\n"
        );
        assert_eq!(
            git(&work, &["rev-list", "--count", "origin/main..HEAD"]),
            "1\n"
        );

        fs::remove_file(root.path().join("during.json")).unwrap();
        fs::write(
            root.path().join("comments-since.json"),
            comment_by_lee("comment-8", "Keep the label too."),
        )
        .unwrap();
        fs::write(root.path().join("assigned-to-agent"), "").unwrap();
        fs::write(
            root.path().join("tasks.json"),
            r#"[{"id": "run-1", "issue_id": "issue-9", "trigger_comment_id": null, "status": "running"}]"#,
        )
        .unwrap();
        let run = StepTools::new(
            Git::discover(&work).unwrap(),
            Multica::new(root.path().join("multica")),
            Some(RunContext {
                run: RunId::from("run-1"),
                agent: steprail_multica::AgentId::from("agent-1"),
            }),
        );
        fs::write(work.join("label.txt"), "label").unwrap();
        run.finish_step("Add the label", "", &[], None).unwrap();
        assert_eq!(
            git(&work, &["rev-list", "--count", "origin/main..HEAD"]),
            "2\n"
        );
    }

    /// A second clone of the remote `checkout` made, as another writer's, on the issue branch
    /// as the remote holds it, with step tools reading the same fake `multica`.
    fn second_clone(root: &Path) -> (PathBuf, StepTools) {
        let other = root.join("other");
        git(
            root,
            &[
                "clone",
                "--quiet",
                root.join("remote.git").to_str().unwrap(),
                "other",
            ],
        );
        for setting in [
            ["user.name", "Other"],
            ["user.email", "other@example.com"],
            ["commit.gpgsign", "false"],
        ] {
            git(&other, &["config", setting[0], setting[1]]);
        }
        git(&other, &["switch", "--quiet", "steprail/APP-12"]);
        let tools = StepTools::new(
            Git::discover(&other).unwrap(),
            Multica::new(root.join("multica")),
            None,
        );
        (other, tools)
    }

    fn remote_head(work: &Path) -> String {
        git(work, &["ls-remote", "origin", "refs/heads/steprail/APP-12"])[..40].to_owned()
    }

    #[test]
    fn a_step_the_remote_moved_past_is_stacked_on_its_commits_and_committed_once_called_again() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        fs::write(work.join("form.txt"), "form").unwrap();
        tools.finish_step("Add the form", "", &[], None).unwrap();
        let (other, other_tools) = second_clone(root.path());
        fs::write(work.join("label.txt"), "label").unwrap();
        tools.finish_step("Add the label", "", &[], None).unwrap();
        let theirs = git(&work, &["rev-parse", "HEAD"]).trim().to_owned();
        fs::remove_file(root.path().join("comment.md")).unwrap();

        fs::write(other.join("button.txt"), "button").unwrap();
        let Err(StepError::StackedStep { received, .. }) =
            other_tools.finish_step("Add the button", "", &[], None)
        else {
            panic!("a step behind the remote was not stacked");
        };
        assert_eq!(
            received
                .iter()
                .map(|commit| (commit.subject.as_str(), commit.author.as_str()))
                .collect::<Vec<_>>(),
            [("Add the label", "Someone")]
        );
        assert_eq!(git(&other, &["rev-parse", "HEAD"]).trim(), theirs);
        assert_eq!(
            git(&other, &["status", "--porcelain=v1"]),
            "?? button.txt\n"
        );
        assert_eq!(remote_head(&work), theirs);
        assert!(!root.path().join("comment.md").exists());

        other_tools
            .finish_step("Add the button", "", &[], None)
            .unwrap();
        assert_eq!(git(&other, &["rev-parse", "HEAD^"]).trim(), theirs);
        assert_eq!(
            remote_head(&work),
            git(&other, &["rev-parse", "HEAD"]).trim()
        );
        assert!(root.path().join("comment.md").exists());
    }

    #[test]
    fn a_step_that_conflicts_with_the_remote_pushes_nothing_and_a_run_sets_its_commits_aside() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        fs::write(work.join("form.txt"), "form").unwrap();
        tools.finish_step("Add the form", "", &[], None).unwrap();
        let (other, other_tools) = second_clone(root.path());
        fs::write(work.join("form.txt"), "form with a label").unwrap();
        tools.finish_step("Label the form", "", &[], None).unwrap();
        let theirs = git(&work, &["rev-parse", "HEAD"]).trim().to_owned();
        let before = git(&other, &["rev-parse", "HEAD"]);

        fs::write(other.join("form.txt"), "form with a button").unwrap();
        let Err(StepError::NotStacked(unstacked)) =
            other_tools.finish_step("Add a button", "", &[], None)
        else {
            panic!("a conflicting step was not refused");
        };
        let told = unstacked.to_string();
        assert!(told.contains("conflict with them in form.txt"), "{told}");
        assert!(told.contains("\"Label the form\" by Someone"), "{told}");
        assert!(told.contains("call finish_step again"), "{told}");
        assert_eq!(git(&other, &["rev-parse", "HEAD"]), before);
        assert_eq!(git(&other, &["status", "--porcelain=v1"]), " M form.txt\n");
        assert_eq!(remote_head(&work), theirs);

        fs::write(root.path().join("assigned-to-agent"), "").unwrap();
        fs::write(
            root.path().join("tasks.json"),
            r#"[{"id": "run-1", "issue_id": "issue-9", "trigger_comment_id": null, "status": "running"}]"#,
        )
        .unwrap();
        let run = StepTools::new(
            Git::discover(&other).unwrap(),
            Multica::new(root.path().join("multica")),
            Some(RunContext {
                run: RunId::from("run-1"),
                agent: steprail_multica::AgentId::from("agent-1"),
            }),
        );
        let Err(StepError::NotStacked(unstacked)) = run.finish_step("Add a button", "", &[], None)
        else {
            panic!("a run's conflicting step was not refused");
        };
        let told = unstacked.to_string();
        let set_aside = git(&other, &["rev-parse", "HEAD@{1}"]);
        assert!(told.contains(&set_aside[..12]), "{told}");
        assert_eq!(
            git(&other, &["show", &format!("{}:form.txt", set_aside.trim())]),
            "form with a button"
        );
        assert_eq!(git(&other, &["rev-parse", "HEAD"]).trim(), theirs);
        assert_eq!(git(&other, &["status", "--porcelain=v1"]), "");
        assert_eq!(remote_head(&work), theirs);
    }

    #[test]
    fn unpushed_steps_stacked_on_the_remote_are_pushed_only_once_the_combined_work_passes() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(
            root.path(),
            "version = 0\n[[checks]]\nname = \"apart\"\nrun = \"! test -e form.txt -a -e button.txt\"\n",
        );
        fs::write(work.join("start.txt"), "start").unwrap();
        tools.finish_step("Start", "", &[], None).unwrap();
        let (other, other_tools) = second_clone(root.path());
        git(
            &other,
            &[
                "config",
                "remote.origin.pushurl",
                root.path().join("gone.git").to_str().unwrap(),
            ],
        );
        fs::write(other.join("button.txt"), "button").unwrap();
        let told = other_tools
            .finish_step("Add the button", "", &[], None)
            .unwrap();
        assert!(told.contains("the push did not succeed"), "{told}");
        git(&other, &["config", "--unset", "remote.origin.pushurl"]);
        fs::write(work.join("form.txt"), "form").unwrap();
        tools.finish_step("Add the form", "", &[], None).unwrap();
        let theirs = git(&work, &["rev-parse", "HEAD"]).trim().to_owned();

        let Err(StepError::StackedCheckFailed { failure, .. }) =
            other_tools.finish_step("Add the button", "", &[], None)
        else {
            panic!("stacked steps were pushed although the combined work fails its checks");
        };
        assert_eq!(failure.name.as_ref(), "apart");
        assert_eq!(git(&other, &["rev-parse", "HEAD^"]).trim(), theirs);
        assert_eq!(remote_head(&work), theirs);
    }

    #[test]
    fn a_step_report_that_was_not_posted_is_posted_once_called_again() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(
            root.path(),
            "version = 0\n[[checks]]\nname = \"tidy\"\nrun = \"true\"\n",
        );
        tools.post_plan("1. Add the form.", &[], None).unwrap();
        let plan = fs::read_to_string(root.path().join("comment.md")).unwrap();
        fs::write(root.path().join("timeline.json"), timeline_of(&[&plan])).unwrap();
        fs::write(root.path().join("refuse-comments"), "").unwrap();
        fs::write(work.join("sign-in.txt"), "form").unwrap();
        let summary = "The form posts to the session endpoint.\n\nIt keeps the address typed.";
        let told = tools
            .finish_step("Add sign-in", summary, &[], None)
            .unwrap();
        assert!(
            told.contains("Could not post the step report on APP-12"),
            "{told}"
        );
        assert!(told.contains("call finish_step again"), "{told}");

        fs::remove_file(root.path().join("refuse-comments")).unwrap();
        let told = tools.finish_step("Add sign-in", "", &[], None).unwrap();
        let head = git(&work, &["rev-parse", "HEAD"]);
        assert_eq!(
            told,
            format!(
                "Posted the step report of {} \"Add sign-in\" on APP-12, which it lacked.",
                &head[..12]
            )
        );
        let report = fs::read_to_string(root.path().join("comment.md")).unwrap();
        assert!(
            report.starts_with("단계를 마쳤습니다: Add sign-in\n"),
            "{report}"
        );
        assert!(
            report.contains(&format!("\n{summary}\n\n- 커밋:")),
            "{report}"
        );
        assert!(report.contains("\n- 플랜: 리비전 1\n"), "{report}");
        assert!(
            report.contains("검사마다의 결과는 커밋한 호출에만 있었습니다."),
            "{report}"
        );
        assert!(
            report.contains(&format!("commit={}", head.trim())),
            "{report}"
        );

        fs::write(
            root.path().join("timeline.json"),
            timeline_of(&[&plan, &report]),
        )
        .unwrap();
        assert!(matches!(
            tools.finish_step("Add sign-in", "", &[], None),
            Err(StepError::NothingChanged)
        ));
    }

    #[test]
    fn an_approver_is_shown_by_the_name_the_trailer_gives_or_else_by_the_user_id() {
        assert_eq!(approver_of("Lee Min <u1>"), "Lee Min");
        assert_eq!(approver_of("<u1>"), "u1");
    }

    /// APP-13, recording no branch, as `multica issue get` reads it.
    const UNRECORDED: &str = r#"{"id": "issue-13", "identifier": "APP-13", "number": 13, "title": "Reset", "description": null, "status": "todo", "project_id": "project-3"}"#;

    /// A listing of `issues`, each `(id, key, status)` recording the same branch.
    fn recording(issues: &[(&str, &str, &str)]) -> String {
        let listed: Vec<serde_json::Value> = issues
            .iter()
            .map(|(id, key, status)| serde_json::json!({"id": id, "identifier": key, "number": number_of(key), "title": key, "status": status, "project_id": "project-3"}))
            .collect();
        serde_json::json!({"issues": listed, "has_more": false}).to_string()
    }

    #[test]
    fn an_issue_records_the_branch_a_session_names_and_keeps_it() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        let written = root.path().join("metadata-args");
        git(&work, &["switch", "--quiet", "--create", "worktree-reset"]);
        fs::write(root.path().join("get-APP-13.json"), UNRECORDED).unwrap();
        let opened = tools
            .open_issue(Some("APP-13"), Some("worktree-reset"))
            .unwrap();
        assert!(
            opened.contains("Branch: `worktree-reset`, where the checkout already was"),
            "{opened}"
        );
        let remote = root.path().join("remote.git");
        let remote = remote.to_str().unwrap();
        assert_eq!(
            fs::read_to_string(&written).unwrap(),
            format!(
                "issue\nmetadata\nset\nissue-13\n--key\nsteprail.repository\n--value\n{remote}\n--type\nstring\n--output\njson\n\
                 issue\nmetadata\nset\nissue-13\n--key\nsteprail.branch\n--value\nworktree-reset\n--type\nstring\n--output\njson\n"
            )
        );

        fs::remove_file(&written).unwrap();
        assert!(matches!(
            tools.open_issue(Some("APP-12"), Some("worktree-reset")),
            Err(StepError::Branch(BranchError::Differs { .. }))
        ));
        tools.open_issue(Some("APP-12"), None).unwrap();
        assert_eq!(
            git(&work, &["branch", "--show-current"]),
            "steprail/APP-12\n"
        );
        assert_eq!(
            fs::read_to_string(&written).unwrap(),
            format!(
                "issue\nmetadata\nset\nissue-9\n--key\nsteprail.repository\n--value\n{remote}\n--type\nstring\n--output\njson\n"
            ),
            "an issue linked before repositories were recorded gets its repository"
        );
        fs::remove_file(&written).unwrap();
        let both = APP_12_RECORDED.replace("REMOTE", remote);
        fs::write(root.path().join("get-APP-12.json"), &both).unwrap();
        tools.open_issue(Some("APP-12"), None).unwrap();
        assert!(!written.exists());

        let created = tools
            .create_issue("Reset", "Reset a forgotten password.", "app", None)
            .unwrap();
        assert!(
            created.starts_with("Created APP-13 (issue-13), assigned it to you and linked this session to it on the branch `steprail/APP-13`, made now from `steprail/APP-12`, which the issue now records."),
            "{created}"
        );
        assert!(
            fs::read_to_string(&written)
                .unwrap()
                .contains("\n--value\nsteprail/APP-13\n")
        );
        assert!(
            fs::read_to_string(root.path().join("create-args"))
                .unwrap()
                .contains("\n--assignee-id\nkim\n"),
            "the issue a local session creates is the signed-in person's"
        );
    }

    #[test]
    fn a_title_multica_refuses_to_create_again_is_answered_with_how_to_link_its_issue() {
        let root = tempfile::tempdir().unwrap();
        let (_work, tools) = checkout(root.path(), "version = 0\n");
        fs::write(root.path().join("refuse-create"), "").unwrap();
        let refused = tools
            .create_issue("Sign-in", "Sign in with a password.", "app", None)
            .unwrap_err();
        assert!(matches!(refused, StepError::NotCreated { .. }), "{refused}");
        assert!(
            refused
                .to_string()
                .contains("call open_issue with its key if it is this work"),
            "{refused}"
        );
    }

    /// APP-12 recording its branch `steprail/APP-12` in the repository `REMOTE`.
    const APP_12_RECORDED: &str = r#"{"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "assignee_type": "member", "assignee_id": "kim", "description": null, "status": "todo", "project_id": "project-3", "metadata": {"steprail.branch": "steprail/APP-12", "steprail.repository": "REMOTE"}}"#;

    #[test]
    fn a_branch_recorded_in_another_repository_is_neither_taken_nor_linked_to() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        let elsewhere = |key: &str, branch: &str| {
            serde_json::json!({"issues": [{"id": format!("id-{key}"), "identifier": key, "number": number_of(key), "title": key, "status": "todo", "project_id": "project-3", "metadata": {"steprail.branch": branch, "steprail.repository": "example.com/acme/other"}}], "has_more": false}).to_string()
        };
        fs::write(
            root.path().join("recorded.json"),
            elsewhere("APP-7", "steprail/APP-12"),
        )
        .unwrap();
        assert!(matches!(tools.linked(), Err(StepError::NotLinked)));

        fs::write(
            root.path().join("recorded.json"),
            elsewhere("APP-7", "worktree-reset"),
        )
        .unwrap();
        git(&work, &["switch", "--quiet", "--create", "worktree-reset"]);
        fs::write(root.path().join("get-APP-13.json"), UNRECORDED).unwrap();
        tools
            .open_issue(Some("APP-13"), Some("worktree-reset"))
            .unwrap();

        fs::write(
            root.path().join("get-APP-8.json"),
            r#"{"id": "issue-8", "identifier": "APP-8", "number": 8, "title": "Form", "description": null, "status": "todo", "project_id": "project-3", "metadata": {"steprail.branch": "steprail/APP-8", "steprail.repository": "example.com/acme/other"}}"#,
        )
        .unwrap();
        let Err(StepError::Branch(BranchError::OtherRepository { recorded, .. })) =
            tools.open_issue(Some("APP-8"), None)
        else {
            panic!("an issue of another repository was opened in this checkout");
        };
        assert_eq!(recorded.as_str(), "example.com/acme/other");
        assert_eq!(
            git(&work, &["branch", "--show-current"]),
            "worktree-reset\n"
        );
    }

    #[test]
    fn a_branch_is_refused_when_it_is_the_base_branch_or_another_unfinished_issue_s() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        fs::write(root.path().join("get-APP-13.json"), UNRECORDED).unwrap();
        assert!(matches!(
            tools.open_issue(Some("APP-13"), Some("main")),
            Err(StepError::Branch(BranchError::BaseBranch { .. }))
        ));
        fs::write(
            root.path().join("recorded.json"),
            recording(&[("issue-7", "APP-7", "todo")]),
        )
        .unwrap();
        let Err(StepError::Branch(BranchError::Taken { holder, .. })) =
            tools.open_issue(Some("APP-13"), Some("worktree-reset"))
        else {
            panic!("a branch another unfinished issue records was taken");
        };
        assert_eq!(holder.as_ref(), "APP-7");
        assert!(matches!(
            tools.create_issue("Reset", "", "project-3", Some("worktree-reset")),
            Err(StepError::Branch(BranchError::Taken { .. }))
        ));
        assert!(matches!(
            tools.open_issue(None, Some("worktree-reset")),
            Err(StepError::BranchWithoutKey)
        ));
        assert!(!root.path().join("created").exists());
        assert!(!root.path().join("metadata-args").exists());
        assert_eq!(
            git(&work, &["branch", "--show-current"]),
            "steprail/APP-12\n"
        );
    }

    #[test]
    fn a_local_session_is_linked_to_the_unfinished_issue_that_records_its_branch() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\n");
        let recorded = root.path().join("recorded.json");
        fs::write(
            &recorded,
            recording(&[("issue-7", "APP-7", "done"), ("issue-9", "APP-12", "todo")]),
        )
        .unwrap();
        assert!(
            tools
                .open_issue(None, None)
                .unwrap()
                .starts_with("APP-12: ")
        );
        fs::write(
            &recorded,
            recording(&[("issue-7", "APP-7", "todo"), ("issue-9", "APP-12", "todo")]),
        )
        .unwrap();
        let Err(StepError::Branch(BranchError::Several { keys, .. })) =
            tools.open_issue(None, None)
        else {
            panic!("a branch two unfinished issues record was linked to one");
        };
        assert_eq!(keys, [IssueKey::from("APP-7"), IssueKey::from("APP-12")]);
        fs::write(
            &recorded,
            recording(&[
                ("issue-7", "APP-7", "done"),
                ("issue-9", "APP-12", "cancelled"),
            ]),
        )
        .unwrap();
        assert!(matches!(
            tools.open_issue(None, None),
            Err(StepError::NotLinked)
        ));

        fs::remove_file(&recorded).unwrap();
        git(&work, &["switch", "--quiet", "--create", "elsewhere"]);
        assert!(matches!(
            tools.open_issue(None, None),
            Err(StepError::NotLinked)
        ));
    }

    #[test]
    fn a_run_works_on_the_branch_its_issue_records_from_a_branch_of_its_own() {
        let root = tempfile::tempdir().unwrap();
        let (work, _) = checkout(root.path(), "version = 0\n");
        git(
            &work,
            &["switch", "--quiet", "--create", "agent/agent-1/run-1"],
        );
        fs::write(
            root.path().join("tasks.json"),
            r#"[{"id": "run-1", "issue_id": "issue-9", "trigger_comment_id": null, "status": "running"}]"#,
        )
        .unwrap();
        fs::write(root.path().join("assigned-to-agent"), "").unwrap();
        let run = StepTools::new(
            Git::discover(&work).unwrap(),
            Multica::new(root.path().join("multica")),
            Some(RunContext {
                run: RunId::from("run-1"),
                agent: steprail_multica::AgentId::from("agent-1"),
            }),
        );
        let opened = run.open_issue(None, None).unwrap();
        assert!(
            opened.contains(
                "Branch: `steprail/APP-12`, which this run follows on a branch of its own"
            ),
            "{opened}"
        );
        assert!(matches!(
            run.open_issue(None, Some("worktree-reset")),
            Err(StepError::BranchInRun)
        ));

        fs::write(work.join("form.txt"), "form").unwrap();
        run.finish_step("Add the form", "", &[], None).unwrap();
        assert_eq!(
            git(
                &work,
                &["ls-remote", "origin", "refs/heads/steprail/APP-12"]
            )[..40],
            git(&work, &["rev-parse", "HEAD"])[..40]
        );
        assert_eq!(
            git(&work, &["branch", "--show-current"]),
            "agent/agent-1/run-1\n"
        );
        assert!(
            !Command::new("git")
                .args(["rev-parse", "--abbrev-ref", "@{upstream}"])
                .current_dir(&work)
                .output()
                .unwrap()
                .status
                .success()
        );

        fs::write(
            root.path().join("get-APP-12.json"),
            r#"{"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "assignee_type": "member", "assignee_id": "kim", "description": null, "status": "todo", "project_id": "project-3"}"#,
        )
        .unwrap();
        assert!(matches!(
            run.open_issue(None, None),
            Err(StepError::NoRecordedBranch { .. })
        ));
    }

    /// A checkout whose contract reads `criteria.md` at the base branch's head as its requirement
    /// sources, doing `on_change` when they change, and opens pull requests by printing a URL; and
    /// a way to change the criteria on the remote's `main` from another clone.
    fn sourced(root: &Path, on_change: &str) -> (PathBuf, StepTools, impl Fn(&str)) {
        let contract = format!(
            "version = 0\n[requirements]\nrun = 'git show \"$STEPRAIL_BASE_BRANCH_HEAD:criteria.md\"'\non_change = \"{on_change}\"\n[pull_request]\nrun = \"echo https://example.com/pull/1\"\n"
        );
        let (work, tools) = checkout_with(
            root,
            &[
                ("steprail.toml", &contract),
                ("criteria.md", "Sign in with Google.\n"),
            ],
        );
        git(
            root,
            &[
                "clone",
                "--quiet",
                root.join("remote.git").to_str().unwrap(),
                "planner",
            ],
        );
        let planner = root.join("planner");
        let change = move |criteria: &str| {
            fs::write(planner.join("criteria.md"), criteria).unwrap();
            git(
                &planner,
                &[
                    "-c",
                    "user.name=Lee",
                    "-c",
                    "user.email=lee@example.com",
                    "commit",
                    "--quiet",
                    "--all",
                    "--message",
                    "Change the criteria",
                ],
            );
            git(&planner, &["push", "--quiet", "origin", "main"]);
        };
        (work, tools, change)
    }

    #[test]
    fn changed_requirement_sources_refuse_the_step_and_the_hand_over_until_a_revision_answers_them()
    {
        let root = tempfile::tempdir().unwrap();
        let (work, tools, change) = sourced(root.path(), "refuse");
        tools.post_plan("1. Add the form.", &[], None).unwrap();
        let first = fs::read_to_string(root.path().join("comment.md")).unwrap();
        assert!(first.contains(" sources="), "{first}");
        fs::write(root.path().join("timeline.json"), timeline_of(&[&first])).unwrap();
        fs::write(work.join("sign-in.txt"), "form").unwrap();
        tools.finish_step("Add the form", "", &[], None).unwrap();

        change("Sign in with Google or GitHub.\n");
        assert!(matches!(
            tools.open_pull_request("Sign-in", ""),
            Err(StepError::PullRequestSourcesChanged(Drift::Changed {
                number: 1
            }))
        ));
        fs::write(
            root.path().join("timeline.json"),
            timeline_of(&["```steprail\nplan-revision version=0 number=1"]),
        )
        .unwrap();
        assert!(matches!(
            tools.open_pull_request("Sign-in", ""),
            Err(StepError::PullRequestSourcesUncompared(_))
        ));
        fs::write(root.path().join("timeline.json"), timeline_of(&[&first])).unwrap();
        fs::write(work.join("sign-in.txt"), "form, both providers").unwrap();
        assert!(matches!(
            tools.finish_step("Add GitHub", "", &[], None),
            Err(StepError::SourcesChanged(Drift::Changed { number: 1 }))
        ));
        assert_eq!(
            git(&work, &["rev-list", "--count", "origin/main..HEAD"]),
            "1\n"
        );

        let told = tools.post_plan("1. Add the form.", &[], None).unwrap();
        assert!(
            told.starts_with("Posted plan revision 2 on APP-12."),
            "{told}"
        );
        let second = fs::read_to_string(root.path().join("comment.md")).unwrap();
        assert!(
            second.contains("\n- 저장소의 요구사항 출처가 바뀌었습니다."),
            "{second}"
        );
        fs::write(
            root.path().join("timeline.json"),
            timeline_of(&[&first, &second]),
        )
        .unwrap();
        tools.finish_step("Add GitHub", "", &[], None).unwrap();
        tools.open_pull_request("Sign-in", "").unwrap();
    }

    #[test]
    fn changed_requirement_sources_are_reported_on_a_step_that_goes_on() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools, change) = sourced(root.path(), "report");
        tools.post_plan("1. Add the form.", &[], None).unwrap();
        let first = fs::read_to_string(root.path().join("comment.md")).unwrap();
        fs::write(root.path().join("timeline.json"), timeline_of(&[&first])).unwrap();
        change("Sign in with Google or GitHub.\n");
        fs::write(work.join("sign-in.txt"), "form").unwrap();
        let told = tools.finish_step("Add the form", "", &[], None).unwrap();
        assert!(
            told.contains("Committed under the plan as it was, but the repository's requirement sources changed after plan revision 1;"),
            "{told}"
        );
        let report = fs::read_to_string(root.path().join("comment.md")).unwrap();
        assert!(
            report.contains("플랜 리비전 1 뒤에 저장소의 요구사항 출처가 바뀌었습니다. 이 단계는 그 리비전의 플랜대로 커밋했습니다."),
            "{report}"
        );
    }

    #[test]
    fn a_step_needs_a_linked_issue_and_an_invalid_contract_is_refused() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools) = checkout(root.path(), "version = 0\nunknown = 1\n");
        fs::write(work.join("a.txt"), "a").unwrap();
        assert!(matches!(
            tools.finish_step("A", "", &[], None),
            Err(StepError::Base(BaseError::Contract { .. }))
        ));
        git(&work, &["switch", "--quiet", "--create", "elsewhere"]);
        assert!(matches!(
            tools.finish_step("A", "", &[], None),
            Err(StepError::NotLinked)
        ));
        assert!(matches!(
            tools.finish_step("two\nlines", "", &[], None),
            Err(StepError::Title)
        ));
    }

    /// A repository whose pictures command pictures `label.txt` once its setup command has run,
    /// counting each setup in `count`.
    fn pictured(root: &Path) -> (PathBuf, StepTools, PathBuf) {
        let count = root.join("setup-count");
        let contract = format!(
            "version = 0\n[[setup]]\nrun = \"printf ready > .ready && echo setup >> '{}'\"\n[evidence.pictures]\nrun = \"sh pictures.sh\"\n",
            count.display()
        );
        let script = r#"test -f .ready || { echo "not set up" >&2; exit 1; }
printf '\211PNG\r\n\032\n%s' "$(cat label.txt)" > "$STEPRAIL_EVIDENCE_DIR/home.png"
printf '{"pictures": [{"place": "home", "state": "default", "file": "home.png"}]}' > "$STEPRAIL_EVIDENCE_DIR/pictures.json"
"#;
        let (work, tools) = checkout_with(
            root,
            &[
                ("steprail.toml", &contract),
                ("pictures.sh", script),
                ("label.txt", "one"),
                (".gitignore", ".ready\n"),
            ],
        );
        fs::write(work.join(".ready"), "ready").unwrap();
        (work, tools, count)
    }

    #[test]
    fn a_step_shows_the_pictures_that_changed_beside_the_base_commit_s() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools, count) = pictured(root.path());
        fs::write(work.join("label.txt"), "two").unwrap();
        let told = tools.finish_step("Relabel", "", &[], None).unwrap();
        assert!(
            told.contains("Pictures: 1 changed, 0 added, 0 removed, 0 the same."),
            "{told}"
        );

        let report = fs::read_to_string(root.path().join("comment.md")).unwrap();
        assert!(
            report.contains("#### 사진\n\n바뀐 곳 1, 더한 곳 0, 뺀 곳 0, 같은 곳 0\n"),
            "{report}"
        );
        assert!(
            report
                .contains("| `home` | `default` | ![이전](./base/1.png) | ![이후](./step/1.png) |"),
            "{report}"
        );
        let args = fs::read_to_string(root.path().join("comment-args")).unwrap();
        assert!(
            args.contains("--attachment\nbase/1.png\n--attachment\nstep/1.png\n"),
            "{args}"
        );
        assert_eq!(
            fs::read_to_string(root.path().join("comment-files")).unwrap(),
            "./base/1.png\n./step/1.png\n"
        );
        assert_eq!(
            git(&work, &["worktree", "list", "--porcelain"])
                .matches("worktree ")
                .count(),
            1
        );

        fs::write(work.join("notes.txt"), "more").unwrap();
        tools.finish_step("Add notes", "", &[], None).unwrap();
        assert_eq!(
            fs::read_to_string(&count).unwrap(),
            "setup\n",
            "the base commit was pictured twice"
        );
    }

    #[test]
    fn a_step_stands_when_its_pictures_cannot_be_taken() {
        let root = tempfile::tempdir().unwrap();
        let (work, tools, _) = pictured(root.path());
        fs::remove_file(work.join(".ready")).unwrap();
        fs::write(work.join("label.txt"), "two").unwrap();
        let told = tools.finish_step("Relabel", "", &[], None).unwrap();
        assert!(told.contains("The step stands without pictures"), "{told}");
        assert!(told.contains("not set up"), "{told}");
        assert_eq!(git(&work, &["log", "-1", "--format=%s"]), "Relabel\n");
        let report = fs::read_to_string(root.path().join("comment.md")).unwrap();
        assert!(
            report.contains(
                "#### 사진\n\n사진 명령이 단계 커밋에서 실패해(종료 코드 1) 사진을 찍지 못했습니다.\n"
            ),
            "{report}"
        );
        assert!(
            !report.contains("not set up"),
            "the output reached the issue: {report}"
        );
    }
}
