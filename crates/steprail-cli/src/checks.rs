use std::fmt;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::process::{Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

use steprail_contract::{Check, Name, Timeout};

use crate::output;
use crate::timeout::{Finished, run_within};

/// A check that exited zero.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Passed {
    pub(crate) name: Name,
    pub(crate) took: Duration,
}

/// How the repository contract's checks ended. They run in order and stop at the first that does
/// not pass, since a later one, such as a test suite, is usually slower and says less.
#[derive(Debug)]
pub(crate) enum Checked {
    AllPassed(Vec<Passed>),
    Failed(Failure),
}

/// The first check that did not pass.
#[derive(Debug)]
pub(crate) struct Failure {
    pub(crate) passed: Vec<Passed>,
    pub(crate) name: Name,
    pub(crate) ended: Ended,
    pub(crate) took: Duration,
    /// The end of what it wrote to stdout and stderr, together.
    pub(crate) output: String,
    pub(crate) not_run: Vec<Name>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ended {
    Exited(ExitStatus),
    TimedOut(Timeout),
}

/// Runs `checks` in order with `sh -c` at `root`, each within its timeout.
pub(crate) fn run(root: &Path, checks: &[Check]) -> io::Result<Checked> {
    let mut passed = Vec::new();
    for (index, check) in checks.iter().enumerate() {
        let limit =
            Duration::try_from(check.timeout.duration()).expect("a timeout is a positive duration");
        let mut log = tempfile::tempfile()?;
        let started = Instant::now();
        let finished = run_within(
            Command::new("sh")
                .arg("-c")
                .arg(check.run.as_ref())
                .current_dir(root)
                .stdin(Stdio::null())
                .stdout(log.try_clone()?)
                .stderr(log.try_clone()?),
            limit,
        )?;
        let took = started.elapsed();
        let ended = match finished {
            Finished::Exited(status) if status.success() => {
                passed.push(Passed {
                    name: check.name.clone(),
                    took,
                });
                continue;
            }
            Finished::Exited(status) => Ended::Exited(status),
            Finished::TimedOut => Ended::TimedOut(check.timeout),
        };
        log.seek(SeekFrom::Start(0))?;
        let mut written = Vec::new();
        log.read_to_end(&mut written)?;
        return Ok(Checked::Failed(Failure {
            passed,
            name: check.name.clone(),
            ended,
            took,
            output: output::tail(&written),
            not_run: checks[index + 1..]
                .iter()
                .map(|check| check.name.clone())
                .collect(),
        }));
    }
    Ok(Checked::AllPassed(passed))
}

/// Names and times, as the agent reads them: `fmt (2.1s), test (63.0s)`.
pub(crate) fn list(passed: &[Passed]) -> String {
    passed
        .iter()
        .map(|check| format!("{} ({:.1}s)", check.name.as_ref(), check.took.as_secs_f64()))
        .collect::<Vec<_>>()
        .join(", ")
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self.name.as_ref();
        match self.ended {
            Ended::Exited(status) => write!(f, "check `{name}` failed ({status})")?,
            Ended::TimedOut(timeout) => write!(
                f,
                "check `{name}` ran past its timeout of {:#} and was stopped",
                timeout.duration()
            )?,
        }
        writeln!(
            f,
            " after {:.1}s, so nothing was committed.",
            self.took.as_secs_f64()
        )?;
        if !self.passed.is_empty() {
            writeln!(f, "Passed before it: {}.", list(&self.passed))?;
        }
        if !self.not_run.is_empty() {
            let names: Vec<&str> = self.not_run.iter().map(AsRef::as_ref).collect();
            writeln!(f, "Not run: {}.", names.join(", "))?;
        }
        write!(f, "Its output:\n{}", self.output.trim_end())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn contract(checks: &str) -> Vec<Check> {
        steprail_contract::RepoContract::parse(&format!("version = 0\n{checks}"))
            .unwrap()
            .checks
    }

    #[test]
    fn checks_stop_at_the_first_failure_with_its_output() {
        let dir = tempfile::tempdir().unwrap();
        let checks = contract(
            r#"
            [[checks]]
            name = "fmt"
            run = "true"
            [[checks]]
            name = "test"
            run = "echo compiling; echo 'assertion failed' >&2; exit 101"
            [[checks]]
            name = "deny"
            run = "touch ran"
            "#,
        );
        let Checked::Failed(failure) = run(dir.path(), &checks).unwrap() else {
            panic!("the failing check passed");
        };
        assert_eq!(failure.name.as_ref(), "test");
        assert_eq!(failure.passed.len(), 1);
        assert!(matches!(failure.ended, Ended::Exited(status) if status.code() == Some(101)));
        assert_eq!(failure.output, "compiling\nassertion failed\n");
        assert_eq!(failure.not_run.len(), 1);
        assert!(!dir.path().join("ran").exists());
        let told = failure.to_string();
        assert!(
            told.starts_with("check `test` failed (exit status: 101) after "),
            "{told}"
        );
        assert!(told.contains("Passed before it: fmt ("), "{told}");
        assert!(told.contains("Not run: deny."), "{told}");
    }

    #[test]
    fn a_check_past_its_timeout_fails() {
        let dir = tempfile::tempdir().unwrap();
        let checks = contract(
            r#"
            [[checks]]
            name = "slow"
            run = "sleep 30"
            timeout = "1s"
            "#,
        );
        let Checked::Failed(failure) = run(dir.path(), &checks).unwrap() else {
            panic!("the slow check passed");
        };
        assert!(matches!(failure.ended, Ended::TimedOut(_)));
        assert!(
            failure
                .to_string()
                .starts_with("check `slow` ran past its timeout of 1s and was stopped"),
            "{failure}"
        );
    }
}
