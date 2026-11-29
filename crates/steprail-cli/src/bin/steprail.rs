//! The `steprail` command. `steprail mcp` serves the step tools to an agent CLI, which starts it
//! as an MCP server at the root of a checkout, in a local session or in a Multica run.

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
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Mcp => steprail_cli::serve_step_tools().await?,
    }
    Ok(())
}
