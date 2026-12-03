//! What the `steprail` binaries do: the step tools, the MCP server an agent CLI starts at the root
//! of a checkout in a local session or a Multica run; the wrappers, the commands custom runtime
//! profiles name, which prepare a run and become its agent CLI in a sandbox; and the smoke test of
//! a Multica deployment.

mod approval;
mod base_commit;
mod checks;
mod git;
mod hidden;
mod issue_branch;
mod mcp;
mod output;
mod pictures;
mod plan_revision;
mod pull_request;
mod setup;
mod sha256;
mod smoke;
mod step_report;
mod step_tools;
mod timeout;
mod work_in_flight;
mod wrapper;

use std::error::Error;
use std::ffi::OsString;
use std::process::ExitCode;

use rmcp::ServiceExt;
use steprail_multica::{MissingVariable, Multica, RunContext};

use crate::git::Git;
use crate::step_tools::StepTools;

/// Why the step tools stopped serving, or never started.
#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    /// The current directory cannot be read.
    #[error("cannot read the current directory: {0}")]
    Directory(#[source] std::io::Error),
    /// The current directory is in no git repository the tools could serve.
    #[error("the step tools serve the git repository they are started in: {0}")]
    Repository(#[source] Box<dyn Error + Send + Sync>),
    /// A run's environment lacks a variable of Multica's integration contract.
    #[error(transparent)]
    Run(#[from] MissingVariable),
    /// The MCP session could not be started.
    #[error("cannot start the MCP session: {0}")]
    Start(#[source] Box<dyn Error + Send + Sync>),
    /// The MCP session ended other than by its client closing it.
    #[error("the MCP session ended abnormally: {0}")]
    Session(#[source] tokio::task::JoinError),
}

/// Serves the step tools over stdio to the agent CLI that started this process, for the git
/// repository of the current directory, until the agent CLI closes the session.
///
/// # Errors
///
/// Returns why the tools could not start, or why the session ended abnormally.
pub async fn serve_step_tools() -> Result<(), ServeError> {
    let dir = std::env::current_dir().map_err(ServeError::Directory)?;
    let git = Git::discover(&dir).map_err(|error| ServeError::Repository(error.into()))?;
    let tools = StepTools::new(git, Multica::from_env(), RunContext::from_env()?);
    let session = mcp::Server::new(tools)
        .serve(rmcp::transport::stdio())
        .await
        .map_err(|error| ServeError::Start(error.into()))?;
    session.waiting().await.map_err(ServeError::Session)?;
    Ok(())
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
