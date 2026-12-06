//! Host commands: what the repository contract at the base commit lets the agent ask the step tools
//! to run, by name, outside any sandbox, for work the agent CLI's sandbox does not let it do.

use std::fmt;
use std::io;
use std::path::Path;

use steprail_contract::{HostCommand, Name};

use crate::checks::{self, Ran};

/// A host command the step tools ran.
#[derive(Debug)]
pub(crate) struct HostRun {
    pub(crate) name: Name,
    pub(crate) ran: Ran,
}

/// Why a host command did not run.
#[derive(Debug, thiserror::Error)]
pub(crate) enum HostCommandError {
    #[error("the contract at the base commit declares no host command `{asked}`; {}", declared_ones(.declared))]
    Undeclared { asked: String, declared: Vec<Name> },
    #[error("the host command could not be started: {0}")]
    Io(io::Error),
}

impl From<io::Error> for HostCommandError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

fn declared_ones(declared: &[Name]) -> String {
    if declared.is_empty() {
        return "it declares none. A repository declares them under `[[host_commands]]` in \
                `steprail.toml` on its base branch"
            .to_owned();
    }
    let names: Vec<String> = declared
        .iter()
        .map(|name| format!("`{}`", name.as_ref()))
        .collect();
    format!("it declares {}", names.join(", "))
}

/// Runs the host command named `name` among `declared` at `root`, as a check runs.
pub(crate) fn run(
    root: &Path,
    declared: &[HostCommand],
    name: &str,
) -> Result<HostRun, HostCommandError> {
    let Some(command) = declared
        .iter()
        .find(|command| command.name.as_ref() == name)
    else {
        return Err(HostCommandError::Undeclared {
            asked: name.to_owned(),
            declared: declared
                .iter()
                .map(|command| command.name.clone())
                .collect(),
        });
    };
    Ok(HostRun {
        name: command.name.clone(),
        ran: checks::run_one(root, &command.run, command.timeout)?,
    })
}

impl fmt::Display for HostRun {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let took = self.ran.took.as_secs_f64();
        match &self.ran.ended {
            Ok(()) => write!(
                f,
                "Host command `{}` passed in {took:.1}s.",
                self.name.as_ref()
            )?,
            Err(failed) => write!(
                f,
                "Host command `{}` {failed} after {took:.1}s.",
                self.name.as_ref()
            )?,
        }
        let output = self.ran.output.trim_end();
        if output.is_empty() {
            return Ok(());
        }
        write!(f, "\nIts output:\n{output}")
    }
}

#[cfg(test)]
mod tests {
    use steprail_contract::RepoContract;

    use super::*;

    fn declared() -> Vec<HostCommand> {
        RepoContract::parse(
            "version = 0\n[[host_commands]]\nname = \"e2e\"\nrun = \"echo browsed; touch ran\"\n\
             [[host_commands]]\nname = \"review\"\nrun = \"echo findings >&2; exit 3\"\n",
        )
        .unwrap()
        .host_commands
    }

    #[test]
    fn a_declared_host_command_runs_at_the_root_and_tells_how_it_ended_with_its_output() {
        let root = tempfile::tempdir().unwrap();
        let passed = run(root.path(), &declared(), "e2e").unwrap();
        assert!(
            root.path().join("ran").exists(),
            "it did not run at the root"
        );
        let told = passed.to_string();
        assert!(told.starts_with("Host command `e2e` passed in "), "{told}");
        assert!(told.ends_with("Its output:\nbrowsed"), "{told}");

        let failed = run(root.path(), &declared(), "review").unwrap().to_string();
        assert!(
            failed.starts_with("Host command `review` failed (exit status: 3) after "),
            "{failed}"
        );
        assert!(failed.ends_with("Its output:\nfindings"), "{failed}");
    }

    #[test]
    fn only_a_host_command_the_contract_declares_runs() {
        let root = tempfile::tempdir().unwrap();
        let Err(refused) = run(root.path(), &declared(), "sh") else {
            panic!("an undeclared command ran");
        };
        assert_eq!(
            refused.to_string(),
            "the contract at the base commit declares no host command `sh`; it declares `e2e`, `review`"
        );
        let Err(none) = run(root.path(), &[], "e2e") else {
            panic!("a command ran where none is declared");
        };
        assert!(none.to_string().contains("it declares none"), "{none}");
    }
}
