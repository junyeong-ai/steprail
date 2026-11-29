//! `steprail-codex`, the wrapper a custom runtime profile of the `codex` protocol family names.

use std::process::ExitCode;

fn main() -> ExitCode {
    steprail_cli::codex_wrapper(std::env::args_os().skip(1).collect())
}
