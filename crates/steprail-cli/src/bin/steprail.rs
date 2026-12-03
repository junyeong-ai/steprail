//! The `steprail` command. `steprail mcp` serves the step tools to an agent CLI, which starts it
//! as an MCP server at the root of a checkout, in a local session or in a Multica run.
//! `steprail work-in-flight` shows a person the unfinished work of a Multica workspace.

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
    Mcp,
    /// Show the unfinished work of the Multica workspace you are signed in to: the plans waiting
    /// on an approval, the runs that stopped, the issues waiting on others, and the unfinished
    /// issues by project. Prints Markdown, or writes it to a Multica doc.
    WorkInFlight(steprail_cli::WorkInFlightArgs),
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Mcp => steprail_cli::serve_step_tools().await?,
        Command::WorkInFlight(args) => print!("{}", steprail_cli::work_in_flight(&args)?),
    }
    Ok(())
}
