use std::fmt;

/// How the daemon started a runtime command, as its environment tells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invocation {
    /// Not a run: the daemon's version or model probe, which gets the daemon's own environment.
    Probe,
    /// A run of an agent.
    Run(RunContext),
}

/// The run a command was started for, from the variables Multica marks as its integration contract.
/// The run token (`MULTICA_TOKEN`), the workspace and the server stay in the environment, where the
/// `multica` CLI reads them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunContext {
    /// `MULTICA_TASK_ID`.
    pub run: RunId,
    /// `MULTICA_AGENT_ID`.
    pub agent: AgentId,
}

/// A variable of the integration contract that a run's environment lacks.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{0}` is not set although `MULTICA_TASK_ID` is; the daemon starts runs with it")]
pub struct MissingVariable(pub &'static str);

const RUN_VARIABLE: &str = "MULTICA_TASK_ID";
const REQUIRED_VARIABLES: [&str; 4] = [
    "MULTICA_TOKEN",
    "MULTICA_AGENT_ID",
    "MULTICA_WORKSPACE_ID",
    "MULTICA_SERVER_URL",
];

impl Invocation {
    /// Reads the process environment.
    ///
    /// # Errors
    ///
    /// Returns the first integration-contract variable a run lacks.
    pub fn from_env() -> Result<Self, MissingVariable> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, MissingVariable> {
        let present = |name: &str| lookup(name).filter(|value| !value.trim().is_empty());
        let Some(run) = present(RUN_VARIABLE) else {
            return Ok(Self::Probe);
        };
        for name in REQUIRED_VARIABLES {
            if present(name).is_none() {
                return Err(MissingVariable(name));
            }
        }
        let agent = present("MULTICA_AGENT_ID").expect("checked with the required variables");
        Ok(Self::Run(RunContext {
            run: RunId(run),
            agent: AgentId(agent),
        }))
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

    fn environment(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let pairs: Vec<(String, String)> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        move |name| {
            pairs
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.clone())
        }
    }

    const RUN: [(&str, &str); 5] = [
        ("MULTICA_TASK_ID", "run-1"),
        ("MULTICA_TOKEN", "mat_x"),
        ("MULTICA_AGENT_ID", "agent-1"),
        ("MULTICA_WORKSPACE_ID", "workspace-1"),
        ("MULTICA_SERVER_URL", "https://multica.example.com"),
    ];

    #[test]
    fn a_run_reads_its_context() {
        assert_eq!(
            Invocation::from_lookup(environment(&RUN)),
            Ok(Invocation::Run(RunContext {
                run: RunId("run-1".to_owned()),
                agent: AgentId("agent-1".to_owned()),
            }))
        );
    }

    #[test]
    fn without_a_run_id_it_is_a_probe() {
        assert_eq!(
            Invocation::from_lookup(environment(&RUN[1..])),
            Ok(Invocation::Probe)
        );
        let blank = [("MULTICA_TASK_ID", " "), RUN[1], RUN[2], RUN[3], RUN[4]];
        assert_eq!(
            Invocation::from_lookup(environment(&blank)),
            Ok(Invocation::Probe)
        );
    }

    #[test]
    fn a_run_without_a_contract_variable_is_refused() {
        for (name, _) in &RUN[1..] {
            let partial: Vec<(&str, &str)> =
                RUN.iter().copied().filter(|(key, _)| key != name).collect();
            assert_eq!(
                Invocation::from_lookup(environment(&partial)),
                Err(MissingVariable(name))
            );
        }
    }
}
