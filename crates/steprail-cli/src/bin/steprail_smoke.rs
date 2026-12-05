//! `steprail-smoke`, the smoke test of a Multica deployment, and the runtime command its check's
//! agent runs.

use std::process::ExitCode;

fn main() -> ExitCode {
    if let Err(error) = steprail_process::end_commands_on_termination() {
        eprintln!("steprail: cannot catch the signals that end it: {error}");
        return ExitCode::FAILURE;
    }
    steprail_cli::smoke(std::env::args_os().skip(1).collect())
}
