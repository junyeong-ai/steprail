//! The Multica surfaces Steprail relies on, and nothing else of Multica: the integration-contract
//! variables the daemon gives a runtime command, and the `multica` CLI calls Steprail makes with the
//! run token, with the parts of their JSON it reads. When Multica changes, this crate is where
//! Steprail follows.

mod cli;
mod run;

pub use cli::{Multica, MulticaError, ProjectResource, Repository, RunIssue};
pub use run::{
    AgentId, CommentId, Invocation, IssueId, MissingVariable, ProjectId, RunContext, RunId,
};
