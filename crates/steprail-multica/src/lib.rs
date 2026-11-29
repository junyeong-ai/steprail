//! The Multica surfaces Steprail relies on, and nothing else of Multica: the integration-contract
//! variables the daemon gives a runtime command, and the `multica` CLI calls Steprail makes, with the
//! parts of their JSON it reads. When Multica changes, this crate is where
//! Steprail follows.

mod cli;
mod ids;
mod run;

pub use cli::{
    ActorType, Comment, Issue, Multica, MulticaError, ProjectResource, Repository, RunIssue,
};
pub use ids::{AgentId, CommentId, IssueId, IssueKey, ProjectId, RunId};
pub use run::{MissingVariable, RunContext};
