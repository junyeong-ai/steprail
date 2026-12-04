//! Which workspace crate may depend on which. `docs/architecture.md` explains why each edge exists or
//! is forbidden; this table is what holds it. A new crate fails the check until it is listed here.

use std::collections::BTreeSet;
use std::path::Path;

use cargo_metadata::MetadataCommand;

/// Each workspace crate and the workspace crates it may depend on, in any dependency kind.
const ALLOWED: &[(&str, &[&str])] = &[
    (
        "steprail-cli",
        &["steprail-contract", "steprail-multica", "steprail-process"],
    ),
    ("steprail-contract", &[]),
    ("steprail-multica", &["steprail-process"]),
    ("steprail-process", &[]),
    ("xtask", &["steprail-contract"]),
];

pub fn check(root: &Path) -> Vec<String> {
    let metadata = match MetadataCommand::new()
        .manifest_path(root.join("Cargo.toml"))
        .no_deps()
        .exec()
    {
        Ok(metadata) => metadata,
        Err(error) => return vec![format!("cargo metadata failed: {error}")],
    };
    let members: BTreeSet<&str> = metadata
        .workspace_packages()
        .iter()
        .map(|package| package.name.as_str())
        .collect();
    let mut findings = Vec::new();
    for package in metadata.workspace_packages() {
        let name = package.name.as_str();
        let Some((_, allowed)) = ALLOWED.iter().find(|(crate_name, _)| *crate_name == name) else {
            findings.push(format!(
                "boundaries: `{name}` is not listed in xtask/src/boundaries.rs; declare which crates it may depend on"
            ));
            continue;
        };
        for dependency in &package.dependencies {
            let target = dependency.name.as_str();
            if members.contains(target) && !allowed.contains(&target) {
                findings.push(format!(
                    "boundaries: `{name}` depends on `{target}`, which docs/architecture.md does not allow"
                ));
            }
        }
    }
    findings
}
