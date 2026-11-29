//! The `steprail` command. `steprail mcp` serves the step tools to an agent CLI, which starts it
//! as an MCP server at the root of a checkout, in a local session or in a Multica run.

mod checks;
mod git;
mod mcp;
mod output;
mod step_report;
mod step_tools;
mod timeout;

use anyhow::Context;
use clap::{Parser, Subcommand};
use rmcp::ServiceExt;
use steprail_multica::{Multica, RunContext};

use crate::git::Git;
use crate::step_tools::StepTools;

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
        Command::Mcp => {
            let dir = std::env::current_dir().context("cannot read the current directory")?;
            let git = Git::discover(&dir)
                .context("the step tools serve the git repository they are started in")?;
            let tools = StepTools::new(git, Multica::from_env(), RunContext::from_env()?);
            let session = mcp::Server::new(tools)
                .serve(rmcp::transport::stdio())
                .await
                .context("cannot start the MCP session")?;
            session.waiting().await?;
        }
    }
    Ok(())
}
