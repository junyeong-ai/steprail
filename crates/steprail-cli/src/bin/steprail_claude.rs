//! `steprail-claude`, the wrapper a custom runtime profile of the `claude` protocol family names.

use std::process::ExitCode;

fn main() -> ExitCode {
    if let Err(error) = steprail_process::end_commands_on_termination() {
        eprintln!("steprail: cannot catch the signals that end it: {error}");
        return ExitCode::FAILURE;
    }
    steprail_cli::claude_wrapper(std::env::args_os().skip(1).collect())
}
