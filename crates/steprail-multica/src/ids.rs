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

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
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
    /// A project's id.
    ProjectId
);
