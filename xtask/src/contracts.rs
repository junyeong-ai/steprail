//! Contract documents rendered from the types `steprail-contract` owns and committed under
//! `contracts/`, one file per contract and major version. `cargo xtask contracts` writes them;
//! `cargo xtask check` fails when one is stale or missing, or when `contracts/` holds a file no type
//! renders, such as the schema of a major version no longer read.

use std::collections::BTreeSet;
use std::path::Path;

use steprail_contract::{PictureManifest, RepoContract, StepTrailers};

const DIR: &str = "contracts";

struct Contract {
    path: String,
    render: fn() -> Result<String, String>,
}

fn contracts() -> Vec<Contract> {
    vec![
        Contract {
            path: format!("{DIR}/steprail-toml.v{}.schema.json", RepoContract::VERSION),
            render: || pretty(serde_json::to_value(RepoContract::schema())),
        },
        Contract {
            path: format!(
                "{DIR}/steprail-trailers.v{}.schema.json",
                StepTrailers::VERSION
            ),
            render: || pretty(serde_json::to_value(StepTrailers::schema())),
        },
        Contract {
            path: format!(
                "{DIR}/steprail-pictures.v{}.schema.json",
                PictureManifest::VERSION
            ),
            render: || pretty(serde_json::to_value(PictureManifest::schema())),
        },
    ]
}

fn pretty(value: Result<serde_json::Value, serde_json::Error>) -> Result<String, String> {
    value
        .and_then(|value| serde_json::to_string_pretty(&value))
        .map(|text| text + "\n")
        .map_err(|error| error.to_string())
}

pub fn write(root: &Path) -> Vec<String> {
    let mut findings = Vec::new();
    for contract in contracts() {
        match (contract.render)() {
            Ok(text) => {
                if let Err(error) = std::fs::write(root.join(&contract.path), text) {
                    findings.push(format!(
                        "contracts: cannot write {}: {error}",
                        contract.path
                    ));
                }
            }
            Err(error) => {
                findings.push(format!(
                    "contracts: cannot render {}: {error}",
                    contract.path
                ));
            }
        }
    }
    findings
}

pub fn check(root: &Path) -> Vec<String> {
    let contracts = contracts();
    let mut findings = Vec::new();
    for contract in &contracts {
        let rendered = match (contract.render)() {
            Ok(rendered) => rendered,
            Err(error) => {
                findings.push(format!(
                    "contracts: cannot render {}: {error}",
                    contract.path
                ));
                continue;
            }
        };
        match std::fs::read_to_string(root.join(&contract.path)) {
            Ok(committed) if committed == rendered => {}
            Ok(_) => findings.push(format!(
                "contracts: {} differs from the types that render it; run `mise run contracts` and commit it",
                contract.path
            )),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => findings.push(format!(
                "contracts: {} is missing; run `mise run contracts` and commit it",
                contract.path
            )),
            Err(error) => findings.push(format!("contracts: cannot read {}: {error}", contract.path)),
        }
    }
    let rendered: BTreeSet<&str> = contracts
        .iter()
        .map(|contract| contract.path.as_str())
        .collect();
    match std::fs::read_dir(root.join(DIR)) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let path = format!("{DIR}/{}", entry.file_name().to_string_lossy());
                if !rendered.contains(path.as_str()) {
                    findings.push(format!(
                        "contracts: {path} is rendered by no type in xtask/src/contracts.rs; delete it or list the contract there"
                    ));
                }
            }
        }
        Err(error) => findings.push(format!("contracts: cannot read {DIR}/: {error}")),
    }
    findings
}
