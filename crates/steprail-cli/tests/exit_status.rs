//! The exit statuses repository tooling relies on beside the reports, as the `steprail` binary
//! gives them.

use std::path::Path;
use std::process::{Command, Output};

/// Runs `steprail` in `dir` with a `multica` that is not there, so no call reaches a real one.
fn steprail(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_steprail"))
        .args(args)
        .current_dir(dir)
        .env("MULTICA_CLI_PATH", dir.join("no-multica"))
        .output()
        .unwrap()
}

fn git(dir: &Path, args: &[&str]) {
    let output = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
}

#[test]
fn a_failed_report_ends_with_1_and_an_argument_it_cannot_read_with_2() {
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "--quiet", "--initial-branch=main"]);
    git(
        dir.path(),
        &[
            "-c",
            "user.name=Someone",
            "-c",
            "user.email=someone@example.com",
            "commit",
            "--quiet",
            "--allow-empty",
            "--message",
            "start",
        ],
    );

    // A clone with no `origin` names no repository, so both fail once they have a worktree to try.
    for (args, failed) in [
        (
            &["publish", "--valid-for", "20m", "--format", "json"][..],
            "/worktrees/0/outcome",
        ),
        (&["work", "review", "--format", "json"][..], "/outcome"),
    ] {
        let output = steprail(dir.path(), args);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {output:?}");
        let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(
            (report["version"].as_i64(), report.pointer(failed)),
            (Some(1), Some(&serde_json::json!("failed"))),
            "{args:?}: {report}"
        );
    }

    let output = steprail(dir.path(), &["work", "review", "--round", "0"]);
    assert_eq!(output.status.code(), Some(2), "{output:?}");
}
