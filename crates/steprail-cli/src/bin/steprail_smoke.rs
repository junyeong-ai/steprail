//! `steprail-smoke`, the smoke test of a Multica deployment, and the runtime command its check's
//! agent runs.

use std::process::ExitCode;

fn main() -> ExitCode {
    steprail_cli::smoke(std::env::args_os().skip(1).collect())
}
