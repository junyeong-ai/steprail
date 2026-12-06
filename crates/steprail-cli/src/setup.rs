//! The repository contract's setup commands, which prepare a checkout before something runs in
//! it: the agent CLI in a run, or the pictures command in a temporary worktree of the base commit.

use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use steprail_contract::SetupCommand;

use crate::timeout::{Failed, run_bounded};

#[derive(Debug, thiserror::Error)]
pub(crate) enum SetupError {
    #[error("setup command `{run}` {failed}")]
    Failed { run: String, failed: Failed },
    #[error("cannot run the setup commands: {0}")]
    Io(io::Error),
}

impl From<io::Error> for SetupError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Runs `commands` in order at `root`, outside any sandbox, keeping what they print in `log`. Only
/// each command line goes to stderr: their output may hold secrets, and the stdout of the wrapper
/// and of the step tools carries a protocol.
pub(crate) fn run(root: &Path, log: &Path, commands: &[SetupCommand]) -> Result<(), SetupError> {
    if commands.is_empty() {
        return Ok(());
    }
    let mut kept = File::create(log)?;
    for command in commands {
        eprintln!("steprail: setup: {}", command.run.as_ref());
        writeln!(kept, "$ {}", command.run.as_ref())?;
        let ran = run_bounded(
            Command::new("sh")
                .arg("-c")
                .arg(command.run.as_ref())
                .current_dir(root)
                .stdin(Stdio::null())
                .stdout(kept.try_clone()?)
                .stderr(kept.try_clone()?),
            command.timeout,
        )?;
        if let Err(failed) = ran {
            return Err(SetupError::Failed {
                run: command.run.as_ref().to_owned(),
                failed,
            });
        }
    }
    Ok(())
}
