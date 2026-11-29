use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::Deserialize;

use crate::values::{Name, Run, Timeout, WritablePath};

/// What a repository declares for Steprail to follow, in `steprail.toml` at its root.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "steprail.toml")]
pub struct RepoContract {
    /// The contract version. This version of Steprail reads `0`.
    #[schemars(extend("const" = RepoContract::VERSION))]
    pub version: i64,
    /// Commands that prepare a fresh checkout, such as installing dependencies. The wrapper runs them
    /// in order at the checkout's root, outside the sandbox, before the agent CLI starts.
    #[serde(default)]
    pub setup: Vec<SetupCommand>,
    /// Where the agent CLI's commands may write outside the workdir and the temporary folder, such as
    /// the caches of the tools they run. The wrapper's and the step tools' own commands need none of
    /// it, since they run outside the sandbox.
    #[serde(default)]
    pub writable: Vec<Writable>,
    /// Commands whose exit status says whether the work holds. The step tools run them in order
    /// before they commit a step, outside any sandbox, and commit only when every one exits zero.
    #[serde(default)]
    pub checks: Vec<Check>,
    /// Commands that record what a commit looks like for people to see.
    #[serde(default)]
    pub evidence: Evidence,
    /// Whose approval the work needs before the step tools commit it.
    #[serde(default)]
    pub approval: Approval,
}

/// Whose approval the work needs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Approval {
    /// Who approves each plan revision. Until the latest plan revision of the issue is approved,
    /// the step tools commit no step. Without it, a plan revision only shows the team the plan.
    pub plan: Option<Approver>,
}

/// Who approves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Approver {
    /// A member of the Multica workspace other than the identity the step tools write as: in a
    /// local session, anyone but the person who opened it; in a Multica run, any member, since
    /// the run writes as its agent. They approve by moving the issue out of `backlog` into a
    /// status that is not finished, after the plan revision was posted.
    AnotherMember,
}

/// The repository's evidence commands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Evidence {
    /// Takes pictures of a commit. Without it, step reports carry no pictures.
    pub pictures: Option<PicturesCommand>,
}

/// The command that takes pictures of the commit checked out where it runs. It writes PNG, JPEG or
/// WebP images and the picture manifest `pictures.json` into the directory
/// `$STEPRAIL_EVIDENCE_DIR` names. The step tools run it outside any sandbox: at the checkout's root
/// for each step commit, and in a temporary worktree of the base commit after its setup commands.
/// A failure is shown on the step report and never fails the step.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PicturesCommand {
    /// The command line.
    pub run: Run,
    /// How long it may run before it is stopped and counted as failed.
    #[serde(default)]
    pub timeout: Timeout,
}

/// A check.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Check {
    /// The name a step report shows.
    pub name: Name,
    /// The command line.
    pub run: Run,
    /// How long it may run before it is stopped and counted as failed.
    #[serde(default)]
    pub timeout: Timeout,
}

/// A command that prepares a fresh checkout.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SetupCommand {
    /// The command line.
    pub run: Run,
    /// How long it may run before it is stopped and counted as failed.
    #[serde(default)]
    pub timeout: Timeout,
}

/// A path outside the workdir that the agent CLI's commands may write.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Writable {
    /// The path. Where a tool writes somewhere else on another system, list each, such as
    /// `~/Library/pnpm/store` on macOS and `~/.local/share/pnpm/store` on Linux. A path a machine
    /// does not have keeps no agent CLI from starting there.
    pub path: WritablePath,
}

/// Why a `steprail.toml` cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum ContractError {
    /// The file is not valid TOML, or a value does not fit its field. The message carries the location.
    #[error("{0}")]
    Syntax(Box<toml::de::Error>),
    /// `version` is absent or not an integer.
    #[error("`version` must be an integer; this Steprail reads version {reads}")]
    MissingVersion {
        /// The version this crate reads.
        reads: i64,
    },
    /// The file declares a version this crate does not read.
    #[error(
        "version {found} is not one this Steprail reads ({reads}); install the Steprail that reads it"
    )]
    UnsupportedVersion {
        /// The declared version.
        found: i64,
        /// The version this crate reads.
        reads: i64,
    },
    /// The values parse but break rules that span fields. Every problem is listed.
    #[error("{}", .0.join("\n"))]
    Invalid(Vec<String>),
}

impl RepoContract {
    /// The file name, at the repository's root.
    pub const FILE: &str = "steprail.toml";

    /// The contract version this crate reads.
    pub const VERSION: i64 = 0;

    /// Parses and checks a `steprail.toml`. The version is read before anything else, so a newer
    /// contract is reported as newer rather than as unknown keys.
    ///
    /// # Errors
    ///
    /// Returns the first syntax error with its location, or every rule the values break.
    pub fn parse(text: &str) -> Result<Self, ContractError> {
        let table: toml::Table = text
            .parse()
            .map_err(|error| ContractError::Syntax(Box::new(error)))?;
        match table.get("version").and_then(toml::Value::as_integer) {
            None => {
                return Err(ContractError::MissingVersion {
                    reads: Self::VERSION,
                });
            }
            Some(found) if found != Self::VERSION => {
                return Err(ContractError::UnsupportedVersion {
                    found,
                    reads: Self::VERSION,
                });
            }
            Some(_) => {}
        }
        let contract: Self =
            toml::from_str(text).map_err(|error| ContractError::Syntax(Box::new(error)))?;
        let problems = contract.problems();
        if problems.is_empty() {
            Ok(contract)
        } else {
            Err(ContractError::Invalid(problems))
        }
    }

    /// The JSON Schema of `steprail.toml`, for editors and for tools that write it.
    #[must_use]
    pub fn schema() -> schemars::Schema {
        schemars::schema_for!(Self)
    }

    fn problems(&self) -> Vec<String> {
        let mut problems = duplicates(
            "writable",
            self.writable.iter().map(|writable| writable.path.as_ref()),
        );
        problems.extend(duplicates(
            "checks",
            self.checks.iter().map(|check| check.name.as_ref()),
        ));
        problems
    }
}

fn duplicates<'a>(field: &str, values: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut repeated = BTreeSet::new();
    for value in values {
        if !seen.insert(value) {
            repeated.insert(value);
        }
    }
    repeated
        .into_iter()
        .map(|value| format!("`{field}` lists `{value}` more than once"))
        .collect()
}
