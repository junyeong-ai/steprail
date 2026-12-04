//! Running a command within a time limit. The command runs in a process group of its own, and once
//! it runs past its limit the whole group is killed, so no process it started outlives it. Its
//! input and output go through files rather than pipes, so a command that writes more than a pipe
//! holds never waits on a reader while its limit runs.

use std::fs::File;
use std::io::{self, Read, Seek, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;

/// How often a running command is looked at.
const POLL: Duration = Duration::from_millis(50);

/// How a command bounded by a time limit ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Finished {
    /// It exited, with this status.
    Exited(ExitStatus),
    /// It ran past its limit, and it and every process it started were killed.
    TimedOut,
}

/// How a command whose output was captured ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Captured {
    /// It exited, with this status and output.
    Exited(Output),
    /// It ran past its limit, and it and every process it started were killed.
    TimedOut,
}

/// Runs `command` in a process group of its own and, when it runs past `limit`, kills the whole
/// group.
///
/// # Errors
///
/// Returns why the command could not be started or waited for.
pub fn run_within(command: &mut Command, limit: Duration) -> io::Result<Finished> {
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

/// Runs `command` as [`run_within`] does, with `input` as its stdin, or nothing, and its stdout
/// and stderr captured.
///
/// # Errors
///
/// Returns why the command could not be started or waited for, or its input or output could not
/// be passed through their files.
pub fn output_within(
    command: &mut Command,
    input: Option<&[u8]>,
    limit: Duration,
) -> io::Result<Captured> {
    let stdin = match input {
        Some(input) => {
            let mut file = tempfile::tempfile()?;
            file.write_all(input)?;
            file.rewind()?;
            Stdio::from(file)
        }
        None => Stdio::null(),
    };
    let stdout = tempfile::tempfile()?;
    let stderr = tempfile::tempfile()?;
    command
        .stdin(stdin)
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?);
    Ok(match run_within(command, limit)? {
        Finished::TimedOut => Captured::TimedOut,
        Finished::Exited(status) => Captured::Exited(Output {
            status,
            stdout: read_back(stdout)?,
            stderr: read_back(stderr)?,
        }),
    })
}

/// What a command wrote to `file`.
fn read_back(mut file: File) -> io::Result<Vec<u8>> {
    let mut written = Vec::new();
    file.rewind()?;
    file.read_to_end(&mut written)?;
    Ok(written)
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

    #[test]
    fn a_command_reads_its_input_and_writes_more_than_a_pipe_holds() {
        let Captured::Exited(output) = output_within(
            Command::new("sh").args(["-c", "cat; head -c 200000 /dev/zero; echo oops >&2"]),
            Some(b"given\n"),
            Duration::from_secs(10),
        )
        .unwrap() else {
            panic!("the command timed out");
        };
        assert!(output.status.success());
        assert!(output.stdout.starts_with(b"given\n"));
        assert_eq!(output.stdout.len(), 6 + 200_000);
        assert_eq!(output.stderr, b"oops\n");
    }
}
