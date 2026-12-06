//! A process told to end while it runs a command, and one that defers it. Each test runs its own
//! binary again as that process, so the signals it sends reach that process alone.

use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
use steprail_process::{defer_termination, end_commands_on_termination, run_within};

/// The folder the process told to end works in; set, it makes the test its binary runs that process.
const FOLDER: &str = "STEPRAIL_TERMINATION_FOLDER";

/// The command the process runs: it starts a process in the background, writes its id to
/// `started` and waits for it.
const STARTS_ONE: &str = "sleep 60 & echo $! > started; wait";

const PATIENCE: Duration = Duration::from_secs(10);

#[test]
fn a_process_told_to_end_kills_the_commands_it_runs_and_exits_with_128_and_the_signal() {
    if let Some(folder) = std::env::var_os(FOLDER) {
        end_commands_on_termination().unwrap();
        run_within(
            Command::new("sh")
                .args(["-c", STARTS_ONE])
                .current_dir(folder),
            Duration::from_secs(60),
        )
        .unwrap();
        panic!("the command ended before the process was told to end");
    }

    let folder = tempfile::tempdir().unwrap();
    let mut process = as_process(
        "a_process_told_to_end_kills_the_commands_it_runs_and_exits_with_128_and_the_signal",
        folder.path(),
    );
    let background = started(folder.path());

    kill(pid(&process), Signal::SIGTERM).unwrap();
    assert_ended(&mut process, Signal::SIGTERM, background);
}

#[test]
fn a_process_that_defers_its_end_goes_on_until_it_is_told_a_second_time() {
    if let Some(folder) = std::env::var_os(FOLDER) {
        let termination = defer_termination().unwrap();
        std::fs::write(Path::new(&folder).join("deferring"), "").unwrap();
        let signal = eventually(|| termination.requested()).expect("no signal came");
        std::fs::write(Path::new(&folder).join("requested"), signal.to_string()).unwrap();
        run_within(
            Command::new("sh")
                .args(["-c", STARTS_ONE])
                .current_dir(folder),
            Duration::from_secs(60),
        )
        .unwrap();
        panic!("the command ended before the process was told to end a second time");
    }

    let folder = tempfile::tempdir().unwrap();
    let mut process = as_process(
        "a_process_that_defers_its_end_goes_on_until_it_is_told_a_second_time",
        folder.path(),
    );
    eventually(|| folder.path().join("deferring").exists().then_some(()))
        .expect("the process did not defer its end");

    kill(pid(&process), Signal::SIGTERM).unwrap();
    let requested = folder.path().join("requested");
    let kept = eventually(|| std::fs::read_to_string(&requested).ok());
    assert_eq!(kept, Some((Signal::SIGTERM as i32).to_string()));
    let background = started(folder.path());
    assert_eq!(
        process.try_wait().unwrap(),
        None,
        "the first signal ended it"
    );

    kill(pid(&process), Signal::SIGINT).unwrap();
    assert_ended(&mut process, Signal::SIGINT, background);
}

/// This test binary, run again as the process the test `name` tells to end, working in `folder`.
fn as_process(name: &str, folder: &Path) -> Child {
    Command::new(std::env::current_exe().unwrap())
        .args([name, "--exact", "--nocapture"])
        .env(FOLDER, folder)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

fn pid(process: &Child) -> Pid {
    Pid::from_raw(i32::try_from(process.id()).unwrap())
}

/// The id of the process the command of the process working in `folder` started in the background.
fn started(folder: &Path) -> i32 {
    let started = folder.join("started");
    eventually(|| std::fs::read_to_string(&started).ok()?.trim().parse().ok())
        .expect("the process started no command")
}

/// That `process` ended on `signal` with the status `128 + signal`, and `background`, which its
/// command started, with it.
fn assert_ended(process: &mut Child, signal: Signal, background: i32) {
    let ended: Option<ExitStatus> = eventually(|| process.try_wait().unwrap());
    let Some(status) = ended else {
        let _ = process.kill();
        panic!("the process did not end on {signal}");
    };
    assert_eq!(status.code(), Some(128 + signal as i32));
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
