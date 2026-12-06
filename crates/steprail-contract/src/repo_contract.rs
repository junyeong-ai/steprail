use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::Deserialize;

use crate::values::{Name, Run, ScopePrefix, Timeout, WritablePath};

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
    /// it, since they run outside the sandbox. Each path is listed once.
    #[serde(default)]
    pub writable: Vec<Writable>,
    /// Commands whose exit status says whether the work holds. The step tools run them in order,
    /// outside any sandbox, as each one's `when` says, and go on only when every one exits zero.
    /// Each has a name no other check has.
    #[serde(default)]
    pub checks: Vec<Check>,
    /// Commands the agent may ask the step tools to run, by name, outside any sandbox: work the
    /// agent CLI's sandbox does not let it do, such as browser tests or a reviewer that is itself an
    /// agent CLI. Each has a name no other host command has.
    #[serde(default)]
    pub host_commands: Vec<HostCommand>,
    /// Commands that record what a commit looks like for people to see.
    #[serde(default)]
    pub evidence: Evidence,
    /// Whose approval the work needs before the step tools commit it.
    #[serde(default)]
    pub approval: Approval,
    /// Opens or updates the issue branch's pull request when the agent hands the work over for
    /// review. Without it, the step tools open none and the branch waits on the remote.
    pub pull_request: Option<PullRequestCommand>,
    /// Reads the requirements the repository keeps in its own files, which each plan revision is
    /// bound to beside the issue's description. Without it, a plan revision answers the
    /// description alone.
    pub requirements: Option<RequirementsCommand>,
    /// Names the scopes a checkout's work touches, which `steprail publish` puts in the issue's
    /// snapshot so that issues sharing a scope are told of each other. Without it, a snapshot names
    /// no scopes and says that no command names them.
    pub scopes: Option<ScopesCommand>,
    /// What `steprail publish` puts in the issue's snapshot beside its scopes.
    #[serde(default)]
    pub snapshot: SnapshotContent,
    /// Prints the items of the repository's roadmap, which `steprail roadmap` keeps as Multica
    /// issues so that the work not started yet is on the board. Without it, a repository's roadmap
    /// is the issues people create in Multica.
    pub roadmap: Option<RoadmapCommand>,
    /// Prints where the work on each branch stands, as the repository reads it from git, which
    /// `steprail branches` brings each branch's issue to. Without it, the work verbs move the issues
    /// as the repository's tooling calls them.
    pub branches: Option<BranchesCommand>,
}

/// What a snapshot holds beside its scopes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SnapshotContent {
    /// Whether it lists the paths the checkout changed. Without it, it lists them.
    #[serde(default)]
    pub paths: SnapshotPaths,
}

/// Whether a snapshot lists the paths its checkout changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotPaths {
    /// It lists them, as many as fit, so other issues' work meets them before they are pushed.
    #[default]
    Listed,
    /// It counts them and lists none, for a repository whose path names are not for everyone who
    /// can read its issues. Other issues meet its paths once they are pushed, and its scopes still.
    Withheld,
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
    /// A member of the Multica workspace who did not post the plan revision and is not the
    /// identity the step tools write as: in a local session, anyone but the person who opened it;
    /// in a Multica run, which writes as its agent, any member but one who posted the revision
    /// from a local session. They approve by moving the issue out of `backlog` into a status that
    /// is not finished, after the plan revision was posted.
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
    /// When it runs.
    #[serde(default)]
    pub when: CheckWhen,
}

/// A host command. The step tools run it at the checkout's root, outside any sandbox and with
/// what the daemon owner's or the person's machine holds, as they run a check: it runs the work in
/// the checkout as it stands. It takes no arguments, so it does only what the contract at the base
/// commit says.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HostCommand {
    /// The name the agent asks for it by.
    pub name: Name,
    /// The command line.
    pub run: Run,
    /// How long it may run before it is stopped and counted as failed.
    #[serde(default)]
    pub timeout: Timeout,
}

/// When a check runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CheckWhen {
    /// Before each step commit, and again before the pull request is opened or updated.
    #[default]
    Step,
    /// Only before the pull request is opened or updated: a check too slow to run at every step,
    /// such as a whole test suite. The contract must then declare `[pull_request]`, without which
    /// no pull request is opened and the check would never run.
    PullRequest,
}

/// The command that opens the issue branch's pull request, or updates it when one is open. The
/// step tools run it at the checkout's root, outside any sandbox, once every check has passed and
/// the branch is pushed. It reads the pull request's title from `STEPRAIL_PULL_REQUEST_TITLE`, its
/// Markdown body from the file `STEPRAIL_PULL_REQUEST_BODY_FILE` names, and the issue key, the
/// issue branch and the base branch it goes into from `STEPRAIL_ISSUE_KEY`,
/// `STEPRAIL_ISSUE_BRANCH` and `STEPRAIL_BASE_BRANCH`. It prints the pull request's `http` or
/// `https` URL as the last line of its standard output.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PullRequestCommand {
    /// The command line.
    pub run: Run,
    /// How long it may run before it is stopped and counted as failed.
    #[serde(default)]
    pub timeout: Timeout,
}

impl PullRequestCommand {
    /// The variable that holds the pull request's title.
    pub const TITLE_VARIABLE: &str = "STEPRAIL_PULL_REQUEST_TITLE";
    /// The variable that names the file holding the pull request's body.
    pub const BODY_FILE_VARIABLE: &str = "STEPRAIL_PULL_REQUEST_BODY_FILE";
    /// The variable that holds the issue key, such as `APP-12`.
    pub const ISSUE_KEY_VARIABLE: &str = "STEPRAIL_ISSUE_KEY";
    /// The variable that holds the issue branch, the pull request's head.
    pub const ISSUE_BRANCH_VARIABLE: &str = "STEPRAIL_ISSUE_BRANCH";
    /// The variable that holds the base branch, the pull request's base: the branch the issue's
    /// project pins its repository to, or else the remote's default branch.
    pub const BASE_BRANCH_VARIABLE: &str = "STEPRAIL_BASE_BRANCH";
}

/// The command that reads the repository's requirement sources: the files where it keeps what the
/// work must do. It prints what they say for the linked issue, and the step tools take the SHA-256
/// of everything it prints as their digest. They run it at the checkout's root, outside any
/// sandbox, after fetching the base branch, and it reads the sources as the base branch holds them
/// at the commit `STEPRAIL_BASE_BRANCH_HEAD` names, so a change published there is seen before this
/// branch takes it in. It also reads the issue key, the issue branch and the base branch from
/// `STEPRAIL_ISSUE_KEY`, `STEPRAIL_ISSUE_BRANCH` and `STEPRAIL_BASE_BRANCH`. A plan revision records
/// the digest; when it differs from the digest at a later step, the revision's approval lapses as it
/// does when the issue's description changes, and `on_change` says what else happens.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RequirementsCommand {
    /// The command line.
    pub run: Run,
    /// How long it may run before it is stopped and counted as failed.
    #[serde(default)]
    pub timeout: Timeout,
    /// What a step and a hand-over for review do when the sources changed since the latest plan
    /// revision.
    #[serde(default)]
    pub on_change: ChangedSources,
}

impl RequirementsCommand {
    /// The variable that holds the commit the remote's base branch is at, fetched just before the
    /// command runs.
    pub const BASE_BRANCH_HEAD_VARIABLE: &str = "STEPRAIL_BASE_BRANCH_HEAD";
}

/// A command that names the scopes a checkout's work touches. `steprail publish` runs it at the
/// checkout's root, outside any sandbox, with the paths the checkout changed since its base commit
/// on its standard input, one per line, and the issue key, the issue branch, the base branch and
/// the base commit in `STEPRAIL_ISSUE_KEY`, `STEPRAIL_ISSUE_BRANCH`, `STEPRAIL_BASE_BRANCH` and
/// `STEPRAIL_BASE_COMMIT`. It prints one scope per
/// line: text without whitespace, whose meaning the repository decides, such as an API, a migration
/// chain or a path it must never change silently. Scopes are compared between the issues of one
/// Multica project whatever repository each records, and between those of other projects that
/// record the same repository, so repositories that serve and use one API name it alike.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScopesCommand {
    /// The command line.
    pub run: Run,
    /// How long it may run before it is stopped and counted as failed.
    #[serde(default)]
    pub timeout: Timeout,
    /// The beginnings a scope may have, each listed once. A publish whose command prints a scope
    /// that begins with none of them writes nothing. They are read at the base commit with the rest
    /// of the contract, so a branch's own change widens them only once it lands. Without them, any
    /// scope is accepted.
    pub prefixes: Option<Vec<ScopePrefix>>,
}

impl ScopesCommand {
    /// The variable that holds the base commit the publish counts the work from, the one its
    /// snapshot records, so that what the command reads relative to it is read from the same
    /// commit.
    pub const BASE_COMMIT_VARIABLE: &str = "STEPRAIL_BASE_COMMIT";

    /// Whether a publish may write `scope`: it begins with one of the prefixes, or none are declared.
    #[must_use]
    pub fn accepts(&self, scope: &str) -> bool {
        self.prefixes
            .as_ref()
            .is_none_or(|prefixes| prefixes.iter().any(|prefix| prefix.begins(scope)))
    }
}

/// The command that prints the repository's roadmap items. `steprail roadmap` runs it at the
/// checkout's root, outside any sandbox, after fetching the base branch, and reads this command
/// from the contract the base branch holds at that commit, which it names in
/// `STEPRAIL_BASE_BRANCH_HEAD` beside the base branch's name in `STEPRAIL_BASE_BRANCH`: the command
/// reads the roadmap there too. Its standard input lists the keys of the items whose issues are
/// unfinished, one to a line. It prints `steprail-roadmap-items.v1`: every item the roadmap plans,
/// and for each key it was given that the roadmap no longer plans, whether that item was done,
/// dropped or is unknown. When it fails, prints what does not fit, or leaves a key it was given
/// unanswered, nothing is written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RoadmapCommand {
    /// The command line.
    pub run: Run,
    /// How long it may run before it is stopped and counted as failed.
    #[serde(default)]
    pub timeout: Timeout,
}

/// The command that prints where the work on each branch stands. `steprail branches` runs it at the
/// checkout's root, outside any sandbox, after fetching the base branch, and reads this command
/// from the contract the base branch holds at that commit, which it names in
/// `STEPRAIL_BASE_BRANCH_HEAD` beside the base branch's name in `STEPRAIL_BASE_BRANCH`. Its standard
/// input lists the branches the repository's unfinished issues record, one to a line. It prints
/// `steprail-branches.v1`, answering each branch it was given once, with `unknown` for one it
/// cannot tell. When it fails, prints what does not fit, or leaves a branch it was given
/// unanswered, nothing is written.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct BranchesCommand {
    /// The command line.
    pub run: Run,
    /// How long it may run before it is stopped and counted as failed.
    #[serde(default)]
    pub timeout: Timeout,
}

/// What happens when the requirement sources changed since the latest plan revision.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChangedSources {
    /// The step is committed and the hand-over goes ahead; the step tools' answer, the step report
    /// and the review summary say the sources changed since that revision.
    #[default]
    Report,
    /// The step is not committed and the work is not handed over until a plan revision for the
    /// sources as they are now is posted.
    Refuse,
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

    /// The file name its schema is published under, in `contracts/` and among the step tools'
    /// resources.
    #[must_use]
    pub fn schema_file() -> String {
        format!("steprail-toml.v{}.schema.json", Self::VERSION)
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
        problems.extend(duplicates(
            "host_commands",
            self.host_commands
                .iter()
                .map(|command| command.name.as_ref()),
        ));
        if let Some(prefixes) = self
            .scopes
            .as_ref()
            .and_then(|scopes| scopes.prefixes.as_ref())
        {
            if prefixes.is_empty() {
                problems.push(
                    "`scopes.prefixes` lists no prefix, so no scope could be published; list the prefixes scopes may have, or leave it out to accept any".to_owned(),
                );
            }
            problems.extend(duplicates(
                "scopes.prefixes",
                prefixes.iter().map(AsRef::as_ref),
            ));
        }
        if self.pull_request.is_none() {
            problems.extend(
                self.checks
                    .iter()
                    .filter(|check| check.when == CheckWhen::PullRequest)
                    .map(|check| {
                        format!(
                            "check `{}` runs only before a pull request, but no `[pull_request]` command opens one",
                            check.name.as_ref()
                        )
                    }),
            );
        }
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
