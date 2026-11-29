//! `steprail-claude`, the wrapper a custom runtime profile of the `claude` protocol family names.

use std::process::ExitCode;

fn main() -> ExitCode {
    steprail_cli::claude_wrapper(std::env::args_os().skip(1).collect())
}
