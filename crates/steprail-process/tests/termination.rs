//! A process told to end while it runs a command. The test runs its own binary again as that
//! process, so the signal it sends reaches that process alone.

use std::process::{Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use steprail_process::{end_commands_on_termination, run_within};

/// This test's name, by which its binary runs it alone.
const NAME: &str =
    "a_process_told_to_end_kills_the_commands_it_runs_and_exits_with_128_and_the_signal";

/// The folder the process told to end works in; set, it makes this test that process.
const FOLDER: &str = "STEPRAIL_TERMINATION_FOLDER";

const PATIENCE: Duration = Duration::from_secs(10);

#[test]
fn a_process_told_to_end_kills_the_commands_it_runs_and_exits_with_128_and_the_signal() {
    if let Some(folder) = std::env::var_os(FOLDER) {
        end_commands_on_termination().unwrap();
        run_within(
            Command::new("sh")
                .args(["-c", "sleep 60 & echo $! > started; wait"])
                .current_dir(folder),
            Duration::from_secs(60),
        )
        .unwrap();
        panic!("the command ended before the process was told to end");
    }

    let folder = tempfile::tempdir().unwrap();
    let mut process = Command::new(std::env::current_exe().unwrap())
        .args([NAME, "--exact", "--nocapture"])
        .env(FOLDER, folder.path())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let started = folder.path().join("started");
    let background: i32 =
        eventually(|| std::fs::read_to_string(&started).ok()?.trim().parse().ok())
            .expect("the process started no command");

    let id = Pid::from_raw(i32::try_from(process.id()).unwrap());
    kill(id, Signal::SIGTERM).unwrap();
    let ended: Option<ExitStatus> = eventually(|| process.try_wait().unwrap());
    let Some(status) = ended else {
        let _ = process.kill();
        panic!("the process did not end on SIGTERM");
    };
    assert_eq!(status.code(), Some(128 + Signal::SIGTERM as i32));
    assert!(
        eventually(|| kill(Pid::from_raw(background), None).is_err().then_some(())).is_some(),
        "process {background}, which the command started in the background, still runs"
    );
}

/// What `found` gives once it gives anything, asked again until [`PATIENCE`] runs out.
fn eventually<T>(mut found: impl FnMut() -> Option<T>) -> Option<T> {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(value) = found() {
            return Some(value);
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(50));
    }
}
