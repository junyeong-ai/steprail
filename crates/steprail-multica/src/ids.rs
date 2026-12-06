use std::fmt;

macro_rules! id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub(crate) String);

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl From<&str> for $name {
            fn from(id: &str) -> Self {
                Self(id.to_owned())
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

/// An issue's number, which its key ends with. Multica counts a workspace's issues up as they are
/// created and gives each the next number, so no two issues of a workspace share one, and of two
/// issues the one with the lower number was created first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IssueNumber(pub(crate) u32);

impl From<u32> for IssueNumber {
    fn from(number: u32) -> Self {
        Self(number)
    }
}

impl fmt::Display for IssueNumber {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

id!(
    /// A run's id: what Multica calls the task id.
    RunId
);
id!(
    /// A Multica agent's id.
    AgentId
);
id!(
    /// An issue's id.
    IssueId
);
id!(
    /// An issue's key, such as `APP-12`: what people read and type, and what Multica calls its
    /// `identifier`.
    IssueKey
);
id!(
    /// A comment's id.
    CommentId
);
id!(
    /// A timeline activity's id, such as a status change's.
    ActivityId
);
id!(
    /// A project's id.
    ProjectId
);
id!(
    /// A Multica user's id: who a member is, and what the timeline records as a member's
    /// `actor_id`.
    UserId
);
id!(
    /// A squad's id: a group of agents whose leader takes the work assigned to it.
    SquadId
);
id!(
    /// A Multica doc's id.
    DocId
);
id!(
    /// A Multica workflow's id: the statuses a project's issues move through and what entering
    /// each hands off to.
    WorkflowId
);
id!(
    /// A status's key, such as `todo`: what an issue records as its status and what
    /// `multica issue status` takes.
    StatusKey
);

impl StatusKey {
    /// The status that parks work. Multica starts no run for an issue in it, and starts the
    /// assigned agent's run when a status change takes the issue out of it.
    #[must_use]
    pub fn backlog() -> Self {
        Self("backlog".to_owned())
    }

    /// The built-in status of work that is ready to start.
    #[must_use]
    pub fn todo() -> Self {
        Self("todo".to_owned())
    }

    /// The built-in status of work under way.
    #[must_use]
    pub fn in_progress() -> Self {
        Self("in_progress".to_owned())
    }

    /// The built-in status of work handed over and awaiting acceptance.
    #[must_use]
    pub fn in_review() -> Self {
        Self("in_review".to_owned())
    }

    /// The built-in status of work that waits on another issue or a person.
    #[must_use]
    pub fn blocked() -> Self {
        Self("blocked".to_owned())
    }

    /// The built-in status of work that landed.
    #[must_use]
    pub fn done() -> Self {
        Self("done".to_owned())
    }

    /// The built-in status of work that was dropped.
    #[must_use]
    pub fn cancelled() -> Self {
        Self("cancelled".to_owned())
    }

    /// Whether this is the backlog.
    #[must_use]
    pub fn is_backlog(&self) -> bool {
        self.0 == "backlog"
    }
}
