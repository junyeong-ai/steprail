use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus};
use std::thread;
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;

/// How often a running command is looked at.
const POLL: Duration = Duration::from_millis(50);

/// How a command bounded by a time limit ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Finished {
    Exited(ExitStatus),
    /// It ran past its limit, and it and every process it started were killed.
    TimedOut,
}

/// Runs `command` in a process group of its own and, when it runs past `limit`, kills the whole
/// group, so no process it started outlives it.
pub(crate) fn run_within(command: &mut Command, limit: Duration) -> io::Result<Finished> {
    let mut child = command.process_group(0).spawn()?;
    let deadline = Instant::now() + limit;
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Finished::Exited(status));
        }
        let now = Instant::now();
        if now >= deadline {
            kill_group(&child)?;
            child.wait()?;
            return Ok(Finished::TimedOut);
        }
        thread::sleep(POLL.min(deadline - now));
    }
}

/// Kills the process group `child` leads. The child has not been waited for, so its id still
/// names that group and no other.
fn kill_group(child: &Child) -> io::Result<()> {
    let leader = i32::try_from(child.id()).expect("a process id fits in pid_t");
    match killpg(Pid::from_raw(leader), Signal::SIGKILL) {
        Ok(()) | Err(Errno::ESRCH) => Ok(()),
        Err(errno) => Err(io::Error::from(errno)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_past_its_limit_is_killed_with_what_it_started() {
        let dir = tempfile::tempdir().unwrap();
        let started = Instant::now();
        let finished = run_within(
            Command::new("sh")
                .args(["-c", "sleep 30 & echo $! > started; sleep 30"])
                .current_dir(dir.path()),
            Duration::from_millis(500),
        )
        .unwrap();
        assert_eq!(finished, Finished::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(5));

        let background: i32 = std::fs::read_to_string(dir.path().join("started"))
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let gone = (0..100).any(|_| {
            let exists = nix::sys::signal::kill(Pid::from_raw(background), None).is_ok();
            if exists {
                thread::sleep(POLL);
            }
            !exists
        });
        assert!(
            gone,
            "process {background}, started in the background, still runs"
        );
    }

    #[test]
    fn a_command_within_its_limit_reports_its_exit() {
        let Finished::Exited(status) = run_within(
            Command::new("sh").args(["-c", "exit 3"]),
            Duration::from_secs(5),
        )
        .unwrap() else {
            panic!("the command timed out");
        };
        assert_eq!(status.code(), Some(3));
    }
}
