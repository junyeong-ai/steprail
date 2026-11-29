//! The Multica surfaces Steprail relies on, and nothing else of Multica: the integration-contract
//! variables the daemon gives a runtime command, and the `multica` CLI calls Steprail makes, with the
//! parts of their JSON it reads. When Multica changes, this crate is where
//! Steprail follows.

mod cli;
mod ids;
mod run;

pub use cli::{
    Actor, AgentRun, Assignee, Blocker, Comment, Issue, Multica, MulticaError, NewIssue,
    PostedComment, Priority, ProjectResource, Repository, RunIssue, RunStart, RunState,
    StatusCatalog, StatusCategory, StatusChange, TimelineEntry, User,
};
pub use ids::{AgentId, CommentId, IssueId, IssueKey, ProjectId, RunId, StatusKey, UserId};
pub use run::{MissingVariable, RunContext};
