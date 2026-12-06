//! The `steprail` command. `steprail mcp` serves the step tools to an agent CLI, which starts it
//! as an MCP server at the root of a checkout, in a local session or in a Multica run.
//! `steprail work-in-flight` shows a person the unfinished work of a Multica workspace.
//! `steprail publish` publishes a checkout's work to its issue. `steprail ask` asks another issue
//! a question for it, and `steprail new-comments` prints what was said since the checkout last read.
//! `steprail work` moves the issue a checkout's branch records as its work moves on, `steprail
//! branches` brings every branch's issue to where the repository says its work stands, and
//! `steprail roadmap` keeps an issue for each item of the repository's roadmap. `steprail schema`
//! prints the schemas of the public contracts this installation knows.

use anyhow::Context;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    version,
    about = "Makes the changes coding agents leave in a repository trustworthy"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Serve the step tools over stdio, as the MCP server an agent CLI starts in a checkout.
    Mcp(steprail_cli::McpArgs),
    /// Show the unfinished work of the Multica workspace you are signed in to: the plans waiting
    /// on an approval, the runs that stopped, the issues waiting on others, and the unfinished
    /// issues by project. Prints Markdown, or writes it to a Multica doc.
    WorkInFlight(steprail_cli::WorkInFlightArgs),
    /// Publish what this checkout holds of its issue's work, pushed or not, to the issue as a
    /// snapshot: the paths it changed and the scopes the repository's contract names. Run it as
    /// often as you like, such as from a hook or a timer; it writes only what changed. `--all`
    /// publishes every worktree of the clone.
    Publish(steprail_cli::PublishArgs),
    /// Ask another issue a question on that issue, for the issue this checkout's branch records.
    /// The question is recorded there, and the answers in its thread come back as that issue's new
    /// comments.
    Ask(steprail_cli::AskArgs),
    /// Print the comments on this checkout's issue it has not read, and the replies to the
    /// questions the issue asked, oldest first, and mark them read. Prints nothing when there is
    /// nothing new, so a hook can put what it prints into a session.
    NewComments(steprail_cli::NewCommentsArgs),
    /// Move the issue the checkout's branch records as its work moves on, as the repository's tooling
    /// calls it: `start`, `review`, `wait`, `note`, `land`, `drop`. Each keeps the issue's status and
    /// leaves at most one comment for the people following it; called again with the same values,
    /// it writes nothing new.
    Work(steprail_cli::WorkArgs),
    /// Keep an issue on the board for each item of the repository's roadmap, as the command its
    /// contract declares prints them: create the issues of new items, bring those whose work has
    /// not started to their items, and close those the roadmap says were done or dropped. Run it
    /// as often as you like, such as after each change to the base branch; it writes only what
    /// changed.
    Roadmap(steprail_cli::RoadmapArgs),
    /// Bring the issue each branch records to where its work stands, as the command the
    /// repository's contract declares reads it from git: under way, in review, waiting, landed or
    /// dropped, by the rules of `steprail work`, from any checkout of the repository. A status
    /// someone moved by hand is moved back with a comment saying so; a branch the repository cannot
    /// tell about is left as it is. Run it as often as you like; it writes only what changed.
    Branches(steprail_cli::BranchesArgs),
    /// Print the JSON Schema of a public contract, such as `steprail-publish.v1.schema.json` for
    /// what `steprail publish --format json` prints, as this installation reads or writes it.
    /// Without a name, list the schemas it knows.
    Schema(steprail_cli::SchemaArgs),
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    steprail_process::end_commands_on_termination()
        .context("cannot catch the signals that end it")?;
    match Cli::parse().command {
        Command::Mcp(args) => steprail_cli::serve_step_tools(&args).await?,
        Command::WorkInFlight(args) => print!("{}", steprail_cli::work_in_flight(&args)?),
        Command::Publish(args) => steprail_cli::publish(&args, &mut std::io::stdout().lock())?,
        Command::Ask(args) => print!("{}", steprail_cli::ask(&args)?),
        Command::NewComments(args) => {
            steprail_cli::new_comments(&args, &mut std::io::stdout().lock())?;
        }
        Command::Schema(args) => print!("{}", steprail_cli::schema(&args)?),
        Command::Work(args) => steprail_cli::work(&args, &mut std::io::stdout().lock())?,
        Command::Roadmap(args) => steprail_cli::roadmap(&args, &mut std::io::stdout().lock())?,
        Command::Branches(args) => steprail_cli::branches(&args, &mut std::io::stdout().lock())?,
    }
    Ok(())
}
