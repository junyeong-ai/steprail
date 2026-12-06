//! What the `steprail` binaries do: the step tools, the MCP server an agent CLI starts at the root
//! of a checkout in a local session or a Multica run; the work in flight of a workspace, for the
//! people who follow it; the snapshot a checkout publishes of its issue's work; the wrappers, the commands custom runtime profiles name, which prepare a
//! run and become its agent CLI in a sandbox; and the smoke test of a Multica deployment.

mod agent_cli;
mod approval;
mod base_branch;
mod base_commit;
mod branches;
mod checks;
mod git;
mod hidden;
mod host_command;
mod in_zone;
mod issue_branch;
mod issue_comment;
mod issue_status;
mod marker;
mod mcp;
mod new_comments;
mod output;
mod pictures;
mod plan_revision;
mod planned_scopes;
mod publish;
mod pull_request;
mod question;
mod requirement_sources;
mod roadmap;
mod scope_notice;
mod setup;
mod sha256;
mod smoke;
mod snapshot;
mod stacking;
mod step_report;
mod step_tools;
mod timeout;
mod work;
mod work_in_flight;
mod wrapper;
mod writer;

use std::error::Error;
use std::ffi::OsString;
use std::io::Write;
use std::process::ExitCode;

use jiff::SignedDuration;
use jiff::tz::TimeZone;
use rmcp::ServiceExt;
use steprail_multica::{DocId, IssueKey, MissingVariable, Multica, RunContext};

use crate::git::Git;
use crate::in_zone::InZone;
use crate::step_tools::StepTools;
use crate::work_in_flight::doc::{self, Target, Written};
use crate::work_in_flight::workspace::{self, Scope};

/// Why the step tools stopped serving, or never started.
#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    /// The current directory cannot be read.
    #[error("cannot read the current directory: {0}")]
    Directory(std::io::Error),
    /// The current directory is in no git repository the tools could serve.
    #[error("the step tools serve the git repository they are started in: {0}")]
    Repository(Box<dyn Error + Send + Sync>),
    /// A run's environment lacks a variable of Multica's integration contract.
    #[error(transparent)]
    Run(#[from] MissingVariable),
    /// The MCP session could not be started.
    #[error("cannot start the MCP session: {0}")]
    Start(Box<dyn Error + Send + Sync>),
    /// The MCP session ended other than by its client closing it.
    #[error("the MCP session ended abnormally: {0}")]
    Session(tokio::task::JoinError),
}

/// What `steprail mcp` is asked to serve.
#[derive(Debug, Default, clap::Args)]
pub struct McpArgs {
    /// Serve only the tools that commit nothing: linking the session to an issue, reading the work
    /// in flight and asking other issues, for a repository whose own tooling makes its commits and
    /// pull requests.
    #[arg(long)]
    without_steps: bool,
}

/// Serves the step tools `args` asks for over stdio to the agent CLI that started this process, for
/// the git repository of the current directory, until the agent CLI closes the session.
///
/// # Errors
///
/// Returns why the tools could not start, or why the session ended abnormally.
pub async fn serve_step_tools(args: &McpArgs) -> Result<(), ServeError> {
    let dir = std::env::current_dir().map_err(ServeError::Directory)?;
    let git = Git::discover(&dir).map_err(|error| ServeError::Repository(error.into()))?;
    let tools = StepTools::new(git, Multica::from_env(), RunContext::from_env()?);
    let claude_code_session = std::env::var(agent_cli::CLAUDE_CODE_SESSION).ok();
    let offered = if args.without_steps {
        mcp::Offered::WithoutSteps
    } else {
        mcp::Offered::All
    };
    let session = mcp::Server::new(tools, offered, claude_code_session)
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|error| ServeError::Start(error.into()))?;
    session.waiting().await.map_err(ServeError::Session)?;
    Ok(())
}

/// What `steprail work-in-flight` is asked to gather, and where it puts it.
#[derive(Debug, clap::Args)]
pub struct WorkInFlightArgs {
    /// A project to gather, by its title, its id, or the start of its id as `multica project
    /// list` shows it; repeat it for more. Without one, every project you can see, and the issues
    /// in none.
    #[arg(long = "project", value_name = "PROJECT")]
    projects: Vec<String>,
    /// Write it to a new Multica doc, which every member of the workspace can read, and print the
    /// doc's id. Needs `--project`.
    #[arg(long, conflicts_with = "doc")]
    new_doc: bool,
    /// Rewrite the Multica doc an earlier `--new-doc` made, unless it was written from the same
    /// facts.
    /// Needs `--project`.
    #[arg(long, value_name = "ID")]
    doc: Option<String>,
}

/// Why `steprail work-in-flight` showed nothing.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct WorkInFlightError(Box<dyn Error + Send + Sync>);

/// Gathers the work in flight of the workspace, as far as the member signed in to Multica can see
/// it: the plans waiting on an approval, the runs that stopped, the issues waiting on others, and
/// the unfinished issues by project. Returns it as Markdown, or writes it to a Multica doc and
/// returns what it did, each ending with a newline.
///
/// # Errors
///
/// Returns why it could not be gathered or written.
pub fn work_in_flight(args: &WorkInFlightArgs) -> Result<String, WorkInFlightError> {
    gather_work_in_flight(args).map_err(WorkInFlightError)
}

fn gather_work_in_flight(args: &WorkInFlightArgs) -> Result<String, Box<dyn Error + Send + Sync>> {
    let multica = Multica::from_env();
    let zone = TimeZone::system();
    let scope = Scope::named(&multica, &args.projects)?;
    let target = match (&args.doc, args.new_doc) {
        (Some(id), _) => Target::Existing(DocId::from(id.as_str())),
        (None, true) => Target::New,
        (None, false) => {
            let viewer = multica.signed_in_user()?;
            let work = workspace::gather(&multica, scope)?;
            return Ok(doc::render(&work, &viewer, &zone));
        }
    };
    Ok(match doc::write(&multica, scope, &target, &zone)? {
        Written::Created(id) => {
            format!(
                "Wrote the work in flight to a new doc, {id}; pass `--doc {id}` to rewrite it.\n"
            )
        }
        Written::Updated(id) => format!("Rewrote doc {id}.\n"),
        Written::Unchanged(id) => {
            format!("Doc {id} was written from the same facts, so it was not rewritten.\n")
        }
    })
}

/// What `steprail publish` is asked to publish.
#[derive(Debug, clap::Args)]
pub struct PublishArgs {
    /// How long the snapshot holds, such as `20m`: how long a publish that stopped is still
    /// believed. How soon a change is seen depends on how often you publish, not on this. Needed
    /// unless `--clear`.
    #[arg(long, value_name = "DURATION", value_parser = positive_duration, required_unless_present_any = ["clear", "planned"])]
    valid_for: Option<SignedDuration>,
    /// The issue to record the current branch for, when neither records anything yet; the
    /// checkout stays where it is. With `--clear`, the issue whose snapshot to remove, from any
    /// checkout of its repository.
    #[arg(long, value_name = "KEY")]
    issue: Option<String>,
    /// Publish even though another checkout's snapshot of the issue still holds. That checkout
    /// publishes the issue no more until it takes it back the same way.
    #[arg(long, conflicts_with = "clear")]
    take_over: bool,
    /// Remove the issue's snapshot, whichever checkout published it, and withdraw the scope
    /// notices it put on other issues, even once the issue is finished.
    #[arg(long)]
    clear: bool,
    /// Declare the scopes the issue's work plans to touch before it changes them, in place of
    /// those declared before, and write no snapshot; with none, remove them. With `--issue`, from
    /// any checkout of the issue's repository.
    #[arg(long, value_name = "SCOPE", num_args = 0.., conflicts_with_all = ["valid_for", "take_over", "clear", "all"])]
    planned: Option<Vec<String>>,
    /// Publish every worktree of this clone whose branch an issue records, reading what they
    /// share of Multica once. A worktree another publish holds is passed over this time.
    #[arg(long, conflicts_with_all = ["issue", "take_over", "clear"])]
    all: bool,
    /// Write only while this checkout is on this branch, whatever else is asked. On another
    /// branch or none, nothing is written and the publish says why. The branch is read once, so
    /// what is written is of the branch compared.
    #[arg(long, value_name = "BRANCH", conflicts_with = "all")]
    branch: Option<String>,
    /// How to print what was done.
    #[arg(long, value_enum, default_value_t = ReportFormat::Text)]
    format: ReportFormat,
}

/// How `steprail publish` and `steprail work` print what they did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
enum ReportFormat {
    /// Sentences, for a person or a hook that hands them to a session.
    Text,
    /// The report on one line, for the repository's tooling: a public contract whose schema
    /// `steprail schema` prints (`steprail-publish.v1.schema.json`, `steprail-work.v1.schema.json`).
    Json,
}

/// A positive duration with units, as the repository contract writes one.
fn positive_duration(text: &str) -> Result<SignedDuration, String> {
    match text.parse::<SignedDuration>() {
        Ok(duration) if duration.is_positive() => Ok(duration),
        Ok(_) => Err(format!("`{text}` is not positive")),
        Err(_) => Err(format!(
            "`{text}` is not a duration with units, such as `90s`, `20m` or `1h 30m`"
        )),
    }
}

/// Why `steprail publish` did not publish what it was asked to.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct PublishError(Box<dyn Error + Send + Sync>);

/// Publishes the work of the checkout the current directory is in to the issue its branch
/// records, as a snapshot in the issue's metadata, as `args` asks, or of every worktree of its
/// clone with `--all`, and writes to `out` what it did, or why there was nothing to publish: a
/// line for each worktree, or the publish report.
///
/// # Errors
///
/// Returns why it could not publish what it was asked to, such as another checkout's snapshot
/// that still holds, or what it did when it published but could not bring a scope notice up to
/// date. With `--all`, it returns every worktree's line when one of them failed so, after
/// publishing the others. As JSON, it writes the report first and returns how many worktrees
/// failed so; it writes none when it could try no worktree.
pub fn publish(args: &PublishArgs, out: &mut dyn Write) -> Result<(), PublishError> {
    let failing = |error: Box<dyn Error + Send + Sync>| PublishError(error);
    let publishing = match (&args.planned, args.valid_for) {
        _ if args.clear => publish::Publishing::Clear {
            issue: args.issue.clone(),
        },
        (Some(scopes), _) => publish::Publishing::Planned {
            issue: args.issue.clone(),
            scopes: scopes.clone(),
        },
        (None, Some(valid_for)) => publish::Publishing::Work {
            valid_for,
            issue: args.issue.clone(),
            take_over: args.take_over,
        },
        (None, None) => unreachable!("clap requires --valid-for unless --clear or --planned"),
    };
    let dir = std::env::current_dir().map_err(|error| failing(error.into()))?;
    let git = Git::discover(&dir).map_err(|error| failing(error.into()))?;
    let (multica, now) = (Multica::from_env(), jiff::Timestamp::now());
    let zone = TimeZone::system();
    let outcomes = match publishing {
        publish::Publishing::Work { valid_for, .. } if args.all => {
            publish::publish_all(&git, &multica, valid_for, now)
                .map_err(|error| failing(error.into()))?
        }
        publishing => {
            let outcome =
                publish::publish(&git, &multica, &publishing, args.branch.as_deref(), now);
            if args.format == ReportFormat::Text {
                let outcome = outcome.map_err(|error| failing(error.into()))?;
                let said = InZone {
                    what: &outcome,
                    zone: &zone,
                };
                return match outcome.failed_notices() {
                    0 => writeln!(out, "{said}").map_err(|error| failing(error.into())),
                    _ => Err(failing(said.to_string().into())),
                };
            }
            publish::WorktreeOutcomes::one(git.root().to_path_buf(), outcome)
        }
    };
    let failed = outcomes.failed();
    let said = InZone {
        what: &outcomes,
        zone: &zone,
    };
    match args.format {
        ReportFormat::Text if failed == 0 => {
            write!(out, "{said}").map_err(|error| failing(error.into()))
        }
        ReportFormat::Text => Err(failing(
            format!("{failed} of these worktrees could not be published:\n{said}").into(),
        )),
        ReportFormat::Json => {
            serde_json::to_writer(&mut *out, &outcomes.report())
                .map_err(|error| failing(error.into()))?;
            writeln!(out)
                .and_then(|()| out.flush())
                .map_err(|error| failing(error.into()))?;
            match failed {
                0 => Ok(()),
                failed => Err(failing(
                    format!(
                        "{failed} of the worktrees reported could not be published, or left a scope notice out of date"
                    )
                    .into(),
                )),
            }
        }
    }
}

/// What `steprail ask` is asked to ask.
#[derive(Debug, clap::Args)]
pub struct AskArgs {
    /// The key of the issue to ask, such as `APP-3`.
    key: String,
    /// The question, in Markdown. Without it, the question is read from standard input.
    #[arg(long)]
    content: Option<String>,
}

/// Why `steprail ask` did not ask, or did not record what it asked.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct AskError(Box<dyn Error + Send + Sync>);

/// Asks the issue `args` names a question on that issue, for the issue this checkout's branch
/// records, and records the question there, whose new comments then hold the answers. Returns
/// what it asked, as one line.
///
/// # Errors
///
/// Returns why it did not ask, such as a checkout whose branch no issue records, or why it asked
/// but did not record the question.
pub fn ask(args: &AskArgs) -> Result<String, AskError> {
    let content = match &args.content {
        Some(content) => content.clone(),
        None => {
            std::io::read_to_string(std::io::stdin()).map_err(|error| AskError(error.into()))?
        }
    };
    let dir = std::env::current_dir().map_err(|error| AskError(error.into()))?;
    let git = Git::discover(&dir).map_err(|error| AskError(error.into()))?;
    StepTools::new(git, Multica::from_env(), None)
        .ask_issue(&args.key, &content)
        .map(|said| format!("{said}\n"))
        .map_err(|error| AskError(error.into()))
}

/// What `steprail new-comments` is asked to read.
#[derive(Debug, clap::Args)]
pub struct NewCommentsArgs {
    /// Read the issue of every worktree of this clone whose branch an issue records, reading what
    /// they share of Multica once.
    #[arg(long)]
    all: bool,
}

/// Why `steprail new-comments` could not read the new comments.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct NewCommentsError(Box<dyn Error + Send + Sync>);

/// Writes to `out` the new comments of the issue this checkout's branch records, or with `--all`
/// of each issue a worktree of its clone is on, oldest first, and the replies to the questions
/// each asked, and once they are written marks them read for the checkout, so comments that could
/// not be written are read again next time. Writes nothing when there is nothing new, so a hook
/// can put what it writes into a session as it is.
///
/// # Errors
///
/// Returns why it could not read them or write them, or, with `--all`, which worktrees it could
/// not read or mark read after writing what it read of the others.
pub fn new_comments(args: &NewCommentsArgs, out: &mut dyn Write) -> Result<(), NewCommentsError> {
    let dir = std::env::current_dir().map_err(|error| NewCommentsError(error.into()))?;
    let git = Git::discover(&dir).map_err(|error| NewCommentsError(error.into()))?;
    let read = new_comments::of_worktrees(&git, &Multica::from_env(), args.all)
        .map_err(|error| NewCommentsError(error.into()))?;
    write!(out, "{read}")
        .and_then(|()| out.flush())
        .map_err(|error| NewCommentsError(error.into()))?;
    read.mark_read()
        .map_err(|failed| NewCommentsError(failed.into()))
}

/// What `steprail roadmap` is asked.
#[derive(Debug, clap::Args)]
pub struct RoadmapArgs {
    /// The project new items' issues are created in, by its title or the start of its id. Without
    /// it, the one project that lists the repository.
    #[arg(long, value_name = "PROJECT")]
    project: Option<String>,
    /// Read the roadmap and the board and print what would be written, writing nothing.
    #[arg(long)]
    dry_run: bool,
}

/// Why `steprail roadmap` could not keep every item's issue.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct RoadmapError(Box<dyn Error + Send + Sync>);

/// Keeps an issue for each item of the roadmap the repository of the checkout the current
/// directory is in declares, and writes to `out` what it did to each.
///
/// # Errors
///
/// Returns why it could not, or, once it kept the others, which items' issues it could not keep.
pub fn roadmap(args: &RoadmapArgs, out: &mut dyn Write) -> Result<(), RoadmapError> {
    let failing = |error: Box<dyn Error + Send + Sync>| RoadmapError(error);
    let dir = std::env::current_dir().map_err(|error| failing(error.into()))?;
    let git = Git::discover(&dir).map_err(|error| failing(error.into()))?;
    let asked = roadmap::Asked {
        project: args.project.clone(),
        dry_run: args.dry_run,
    };
    let kept = roadmap::run(&git, &Multica::from_env(), &asked, jiff::Timestamp::now())
        .map_err(|error| failing(error.into()))?;
    match kept.failed() {
        0 => write!(out, "{kept}").map_err(|error| failing(error.into())),
        failed => Err(failing(
            format!("{failed} of the roadmap's items could not be kept:\n{kept}").into(),
        )),
    }
}

/// What `steprail branches` is asked.
#[derive(Debug, clap::Args)]
pub struct BranchesArgs {
    /// The project whose base branch the contract is read at, by its title or the start of its id.
    /// Without it, the one project that lists the repository.
    #[arg(long, value_name = "PROJECT")]
    project: Option<String>,
    /// Read the branches and the board and print what would be written, writing nothing.
    #[arg(long)]
    dry_run: bool,
}

/// Why `steprail branches` could not bring every branch's issue to where its work stands.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct BranchesError(Box<dyn Error + Send + Sync>);

/// Brings the issue each branch of the repository the current directory is in records to where
/// the work on the branch stands, as the repository's branches command says, and writes to `out`
/// what it did to each.
///
/// # Errors
///
/// Returns why it could not, or, once it brought the others, which branches' issues it could not.
pub fn branches(args: &BranchesArgs, out: &mut dyn Write) -> Result<(), BranchesError> {
    let failing = |error: Box<dyn Error + Send + Sync>| BranchesError(error);
    let dir = std::env::current_dir().map_err(|error| failing(error.into()))?;
    let git = Git::discover(&dir).map_err(|error| failing(error.into()))?;
    let asked = branches::Asked {
        project: args.project.clone(),
        dry_run: args.dry_run,
    };
    let kept = branches::run(&git, &Multica::from_env(), &asked, jiff::Timestamp::now())
        .map_err(|error| failing(error.into()))?;
    match kept.failed() {
        0 => write!(out, "{kept}").map_err(|error| failing(error.into())),
        failed => Err(failing(
            format!("{failed} of the branches' issues could not be brought:\n{kept}").into(),
        )),
    }
}

/// What `steprail work` is asked to do to the issue the checkout's branch records.
#[derive(Debug, clap::Args)]
pub struct WorkArgs {
    #[command(subcommand)]
    verb: WorkVerb,
    /// Write only while this checkout is on this branch. On another branch or none, nothing is
    /// written and the call says why. The branch is read once.
    #[arg(long, value_name = "BRANCH", global = true)]
    branch: Option<String>,
    /// The commit the work is at, recorded in the comment.
    #[arg(long, value_name = "COMMIT", global = true)]
    commit: Option<String>,
    /// How to print what was done.
    #[arg(long, value_enum, default_value_t = ReportFormat::Text, global = true)]
    format: ReportFormat,
}

/// The stage the work on the branch reaches.
#[derive(Debug, clap::Subcommand)]
enum WorkVerb {
    /// The work is under way: link the branch to an issue, creating it when none records the
    /// branch, and keep it in `in_progress`. Called again, it links the same issue. Multica creates
    /// no issue while an unfinished one of the project has the same title and names that one, which
    /// --issue links. An issue it creates is noted in the git common directory under
    /// `steprail/work-start/` until it records the branch, so that a call stopped in between is
    /// finished by the next one.
    Start {
        /// The issue to link when none records the branch, by key or id.
        #[arg(long, value_name = "KEY")]
        issue: Option<String>,
        /// Move the record of the issue --issue names from the branch it records to this one,
        /// withdrawing what was published from that branch.
        #[arg(long, requires = "issue")]
        rebind: bool,
        /// The title of the issue to create, which an issue linked already is brought to.
        #[arg(long, value_name = "TITLE")]
        title: Option<String>,
        /// The description of the issue to create, in Markdown, which an issue linked already is
        /// brought to.
        #[arg(long, value_name = "TEXT", value_parser = clap::builder::NonEmptyStringValueParser::new())]
        description: Option<String>,
        /// The project the issue must be in, and a new one is created in. Without it, a new issue
        /// goes to the one project that lists the repository.
        #[arg(long, value_name = "PROJECT")]
        project: Option<String>,
        /// The member a new issue, or one with no assignee, is assigned to: their name or the start
        /// of their user id. An assignee the issue has stays.
        #[arg(long, value_name = "MEMBER")]
        assignee: Option<String>,
        /// The roadmap item the work goes under, by its key or one of its refs: the issue is
        /// created as a sub-issue of the item's issue, in its project, and the item's issue moves
        /// to `in_progress` while its work has not started. An issue the branch records, or one an
        /// earlier call created on the branch, must be a sub-issue of it.
        #[arg(long, value_name = "ITEM", conflicts_with = "issue")]
        parent: Option<String>,
        /// One line for the people following the issue, such as what a review round asked for.
        #[arg(long, value_name = "LINE", value_parser = one_line)]
        message: Option<String>,
    },
    /// The work is handed over for review: `in_review`.
    Review {
        /// The review round, from 1.
        #[arg(long, value_name = "N", value_parser = clap::value_parser!(u32).range(1..))]
        round: Option<u32>,
        /// The pull request under review, once there is one.
        #[arg(long, value_name = "URL")]
        pull_request: Option<String>,
        /// One line for the people following the issue.
        #[arg(long, value_name = "LINE", value_parser = one_line)]
        message: Option<String>,
    },
    /// The work waits on other issues or on what the message says: `blocked`.
    Wait {
        /// What it waits on, in one line.
        #[arg(long, value_name = "LINE", value_parser = one_line)]
        message: String,
        /// An issue it waits on, by key; repeat for several.
        #[arg(long, value_name = "KEY")]
        on: Vec<String>,
    },
    /// Record a pause or a hand-over, such as the head commit and what comes next, moving no
    /// status.
    Note {
        /// What to record, in one line.
        #[arg(long, value_name = "LINE", value_parser = one_line)]
        message: String,
    },
    /// The work landed: withdraw its snapshot and scope notices, then `done`. The issue of the
    /// roadmap item it goes under is closed too once the roadmap no longer plans the item and every
    /// sub-issue of it is finished.
    Land {
        /// The pull request that landed it.
        #[arg(long, value_name = "URL")]
        pull_request: Option<String>,
        /// One line for the people following the issue.
        #[arg(long, value_name = "LINE", value_parser = one_line)]
        message: Option<String>,
    },
    /// The work was dropped: withdraw its snapshot and scope notices, then `cancelled`. The issue
    /// of the roadmap item it goes under is closed too once the roadmap no longer plans the item and
    /// every sub-issue of it is finished.
    Drop {
        /// One line for the people following the issue.
        #[arg(long, value_name = "LINE", value_parser = one_line)]
        message: Option<String>,
    },
}

/// A non-empty line: what a comment's first line, which notifications show alone, can hold.
fn one_line(text: &str) -> Result<String, String> {
    if text.trim().is_empty() {
        return Err("it is empty".to_owned());
    }
    if text.contains(['\n', '\r']) {
        return Err("it holds a line break; give one line".to_owned());
    }
    Ok(text.to_owned())
}

impl WorkArgs {
    fn call(&self) -> work::Call {
        let (verb, message) = match &self.verb {
            WorkVerb::Start {
                issue,
                rebind,
                title,
                description,
                project,
                assignee,
                parent,
                message,
            } => (
                work::Verb::Start(work::Start {
                    issue: issue.clone(),
                    rebind: *rebind,
                    title: title.clone(),
                    description: description.clone(),
                    project: project.clone(),
                    assignee: assignee.clone(),
                    parent: parent.clone(),
                }),
                message.clone(),
            ),
            WorkVerb::Review {
                round,
                pull_request,
                message,
            } => (
                work::Verb::Review {
                    round: *round,
                    pull_request: pull_request.clone(),
                },
                message.clone(),
            ),
            WorkVerb::Wait { message, on } => (
                work::Verb::Wait {
                    on: on.iter().map(|key| IssueKey::from(key.as_str())).collect(),
                },
                Some(message.clone()),
            ),
            WorkVerb::Note { message } => (work::Verb::Note, Some(message.clone())),
            WorkVerb::Land {
                pull_request,
                message,
            } => (
                work::Verb::Land {
                    pull_request: pull_request.clone(),
                },
                message.clone(),
            ),
            WorkVerb::Drop { message } => (work::Verb::Drop, message.clone()),
        };
        work::Call {
            verb,
            expected_branch: self.branch.clone(),
            message,
            commit: self.commit.clone(),
        }
    }
}

/// Why `steprail work` could not do what it was asked.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct WorkError(Box<dyn Error + Send + Sync>);

/// Does what `args` asks to the issue the branch of the checkout the current directory is in
/// records, and writes to `out` what it did, as a sentence or the work report.
///
/// # Errors
///
/// Returns why it could not do it. As JSON, it writes the report, failed, first; it writes none
/// when it could not read the checkout.
pub fn work(args: &WorkArgs, out: &mut dyn Write) -> Result<(), WorkError> {
    let failing = |error: Box<dyn Error + Send + Sync>| WorkError(error);
    let dir = std::env::current_dir().map_err(|error| failing(error.into()))?;
    let git = Git::discover(&dir).map_err(|error| failing(error.into()))?;
    let outcome = work::run(
        &git,
        &Multica::from_env(),
        &args.call(),
        jiff::Timestamp::now(),
    );
    match args.format {
        ReportFormat::Text => {
            let outcome = outcome.map_err(|error| failing(error.into()))?;
            writeln!(out, "{outcome}").map_err(|error| failing(error.into()))
        }
        ReportFormat::Json => {
            let reported = match &outcome {
                Ok(outcome) => outcome.reported(),
                Err(error) => steprail_contract::WorkOutcome::Failed {
                    error: error.to_string(),
                },
            };
            serde_json::to_writer(&mut *out, &steprail_contract::WorkReport::new(reported))
                .map_err(|error| failing(error.into()))?;
            writeln!(out)
                .and_then(|()| out.flush())
                .map_err(|error| failing(error.into()))?;
            outcome.map(drop).map_err(|error| failing(error.into()))
        }
    }
}

/// What `steprail schema` is asked to print.
#[derive(Debug, clap::Args)]
pub struct SchemaArgs {
    /// The schema to print, by its file name, such as `steprail-publish.v1.schema.json`. Without
    /// it, the file names of every schema this installation knows, one to a line.
    #[arg(value_name = "FILE")]
    file: Option<String>,
}

/// Why `steprail schema` printed no schema.
#[derive(Debug, thiserror::Error)]
#[error(transparent)]
pub struct SchemaError(Box<dyn Error + Send + Sync>);

/// The schema of the public contract `args` names, as the file of that name under `contracts/`
/// holds it for this version, or the file names of every one this installation knows.
///
/// # Errors
///
/// Returns why it printed none, such as a name this installation does not know.
pub fn schema(args: &SchemaArgs) -> Result<String, SchemaError> {
    let schemas = steprail_contract::schemas();
    let Some(file) = &args.file else {
        return Ok(schemas
            .iter()
            .flat_map(|contract| [contract.file.as_str(), "\n"])
            .collect());
    };
    let Some(contract) = schemas.iter().find(|contract| &contract.file == file) else {
        let known: Vec<&str> = schemas
            .iter()
            .map(|contract| contract.file.as_str())
            .collect();
        return Err(SchemaError(
            format!(
                "this installation knows no schema `{file}`; it knows {}",
                known.join(", ")
            )
            .into(),
        ));
    };
    contract.text().map_err(|error| SchemaError(error.into()))
}

/// Runs `steprail-claude` with the arguments after its name: Claude Code unchanged outside a run,
/// and in a run Claude Code at the checkout's root, in its sandbox, with the step tools. It returns
/// only when it does not become Claude Code.
pub fn claude_wrapper(args: Vec<OsString>) -> ExitCode {
    wrapper::claude::main(args)
}

/// Runs `steprail-codex` with the arguments after its name: Codex unchanged outside a run and for
/// any call that is not `app-server`, and in a run Codex in its sandbox with the step tools, its
/// threads opened at the checkout's root. It returns only when it does not become Codex or when
/// the Codex it relays to ends.
pub fn codex_wrapper(args: Vec<OsString>) -> ExitCode {
    wrapper::codex::main(args)
}

/// Runs `steprail-smoke` with the arguments after its name: outside a run, the check of a Multica
/// deployment, which exits with failure when anything Steprail relies on does not hold; in a run,
/// the probe the daemon starts for the check's issue.
pub fn smoke(args: Vec<OsString>) -> ExitCode {
    smoke::main(args)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::path::Path;

    use super::*;

    #[test]
    fn schema_lists_and_prints_the_files_under_contracts_and_refuses_a_name_it_does_not_know() {
        let contracts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts");
        let files: BTreeSet<String> = std::fs::read_dir(&contracts)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        let listed = schema(&SchemaArgs { file: None }).unwrap();
        assert_eq!(
            listed.lines().map(str::to_owned).collect::<BTreeSet<_>>(),
            files
        );
        for file in &files {
            let printed = schema(&SchemaArgs {
                file: Some(file.clone()),
            })
            .unwrap();
            assert_eq!(
                printed,
                std::fs::read_to_string(contracts.join(file)).unwrap()
            );
        }
        let refused = schema(&SchemaArgs {
            file: Some("steprail-publish.v9.schema.json".to_owned()),
        })
        .unwrap_err()
        .to_string();
        assert!(
            refused.contains("knows no schema `steprail-publish.v9.schema.json`")
                && refused.contains("steprail-publish.v1.schema.json"),
            "{refused}"
        );
    }
}
