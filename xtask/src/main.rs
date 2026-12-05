//! Repository checks that no linter covers, run as `cargo xtask <command>`.
//!
//! - `check`: crate boundaries (`boundaries.rs`), glossary words (`glossary.rs`), the length of the
//!   documents whose role is short and the module map (`documents.rs`), relative Markdown links
//!   (`links.rs`), and contract freshness (`contracts.rs`).
//! - `contracts`: render the contracts into `contracts/` (`contracts.rs`).
//! - `commit-msg <file>`: the commit message form (`commit_msg.rs`), run by `.githooks/commit-msg`.

mod boundaries;
mod commit_msg;
mod contracts;
mod documents;
mod glossary;
mod links;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

fn main() -> ExitCode {
    let root = repo_root();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let findings = match args.first().map(String::as_str) {
        Some("check") => {
            let mut findings = boundaries::check(&root);
            findings.extend(glossary::check(&root));
            findings.extend(documents::check(&root));
            findings.extend(links::check(&root));
            findings.extend(contracts::check(&root));
            findings
        }
        Some("contracts") => contracts::write(&root),
        Some("commit-msg") => match args.get(1) {
            Some(path) => match std::fs::read_to_string(path) {
                Ok(message) => commit_msg::check(&message, &commit_msg::scopes(&root)),
                Err(error) => vec![format!("cannot read {path}: {error}")],
            },
            None => vec!["usage: cargo xtask commit-msg <file>".to_owned()],
        },
        _ => vec!["usage: cargo xtask <check | contracts | commit-msg <file>>".to_owned()],
    };
    if findings.is_empty() {
        return ExitCode::SUCCESS;
    }
    for finding in &findings {
        eprintln!("{finding}");
    }
    ExitCode::FAILURE
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives one level below the repository root")
        .to_path_buf()
}
