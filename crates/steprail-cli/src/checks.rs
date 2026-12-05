use std::fmt;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use steprail_contract::{Check, CheckWhen, Name, Run, Timeout};

use crate::output;
use crate::timeout::{Failed, run_bounded};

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
    pub(crate) failed: Failed,
    pub(crate) took: Duration,
    /// The end of what it wrote to stdout and stderr, together.
    pub(crate) output: String,
    pub(crate) not_run: Vec<Name>,
}

/// Runs in order, with `sh -c` at `root` and each within its timeout, the `checks` that run at
/// `moment`: at a step those for steps, and before a pull request every one, since commits made
/// outside the step tools may have passed none.
pub(crate) fn run(root: &Path, checks: &[Check], moment: CheckWhen) -> io::Result<Checked> {
    let checks: Vec<&Check> = checks
        .iter()
        .filter(|check| moment == CheckWhen::PullRequest || check.when == CheckWhen::Step)
        .collect();
    let mut passed = Vec::new();
    for (index, check) in checks.iter().enumerate() {
        let ran = run_one(root, &check.run, check.timeout)?;
        let Err(failed) = ran.ended else {
            passed.push(Passed {
                name: check.name.clone(),
                took: ran.took,
            });
            continue;
        };
        return Ok(Checked::Failed(Failure {
            passed,
            name: check.name.clone(),
            failed,
            took: ran.took,
            output: ran.output,
            not_run: checks[index + 1..]
                .iter()
                .map(|check| check.name.clone())
                .collect(),
        }));
    }
    Ok(Checked::AllPassed(passed))
}

/// How a command of the repository contract ended when the step tools ran it.
#[derive(Debug)]
pub(crate) struct Ran {
    pub(crate) ended: Result<(), Failed>,
    pub(crate) took: Duration,
    /// The end of what it wrote to stdout and stderr, together.
    pub(crate) output: String,
}

/// Runs `run` with `sh -c` at `root`, without input, within `timeout`.
pub(crate) fn run_one(root: &Path, run: &Run, timeout: Timeout) -> io::Result<Ran> {
    let mut log = tempfile::tempfile()?;
    let started = Instant::now();
    let ended = run_bounded(
        Command::new("sh")
            .arg("-c")
            .arg(run.as_ref())
            .current_dir(root)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log.try_clone()?),
        timeout,
    )?;
    let took = started.elapsed();
    log.seek(SeekFrom::Start(0))?;
    let mut written = Vec::new();
    log.read_to_end(&mut written)?;
    Ok(Ran {
        ended,
        took,
        output: output::tail(&written),
    })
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
        write!(f, "check `{}` {}", self.name.as_ref(), self.failed)?;
        writeln!(f, " after {:.1}s.", self.took.as_secs_f64())?;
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
        let Checked::Failed(failure) = run(dir.path(), &checks, CheckWhen::Step).unwrap() else {
            panic!("the failing check passed");
        };
        assert_eq!(failure.name.as_ref(), "test");
        assert_eq!(failure.passed.len(), 1);
        assert!(matches!(failure.failed, Failed::Exited(status) if status.code() == Some(101)));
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
    fn a_check_for_the_pull_request_runs_only_before_it() {
        let dir = tempfile::tempdir().unwrap();
        let checks = contract(
            r#"
            [[checks]]
            name = "lint"
            run = "true"
            [[checks]]
            name = "e2e"
            run = "touch e2e"
            when = "pull_request"
            [pull_request]
            run = "true"
            "#,
        );
        let names = |checked: Checked| match checked {
            Checked::AllPassed(passed) => passed
                .into_iter()
                .map(|passed| passed.name.as_ref().to_owned())
                .collect::<Vec<_>>(),
            Checked::Failed(failure) => panic!("{failure}"),
        };
        assert_eq!(
            names(run(dir.path(), &checks, CheckWhen::Step).unwrap()),
            ["lint"]
        );
        assert!(!dir.path().join("e2e").exists());
        assert_eq!(
            names(run(dir.path(), &checks, CheckWhen::PullRequest).unwrap()),
            ["lint", "e2e"]
        );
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
        let Checked::Failed(failure) = run(dir.path(), &checks, CheckWhen::Step).unwrap() else {
            panic!("the slow check passed");
        };
        assert!(matches!(failure.failed, Failed::TimedOut(_)));
        assert!(
            failure
                .to_string()
                .starts_with("check `slow` ran past its timeout of 1s and was stopped"),
            "{failure}"
        );
    }
}
