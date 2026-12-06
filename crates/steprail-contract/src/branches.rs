use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::Deserialize;

/// What a repository's branches command prints: where the work on each branch it was given stands,
/// as the repository reads it from git, which `steprail branches` brings that branch's issue to.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "steprail branches")]
pub struct BranchFacts {
    /// The format version. This version of Steprail reads `1`.
    #[schemars(extend("const" = BranchFacts::VERSION))]
    pub version: i64,
    /// One entry per branch the command was given.
    pub branches: Vec<BranchFact>,
}

/// Where the work on one branch stands, by `state`. Its issue is brought there as the work verb of
/// the same name would bring it: a status a member chose in backlog, one of a project that follows
/// a workflow of its own, and a finished issue stay where they are.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum BranchFact {
    /// The work is under way, or back from a review that asked for changes: `in_progress`, as
    /// `steprail work start` keeps an issue that records the branch.
    Working {
        /// The branch.
        #[schemars(regex(pattern = r"^\S+$"))]
        branch: String,
        /// One line for the people following the issue, such as what a review asked for.
        #[schemars(regex(pattern = r"^[^\r\n]*\S[^\r\n]*$"))]
        message: Option<String>,
        /// The commit the line is about.
        #[schemars(regex(pattern = r"^\S+$"))]
        commit: Option<String>,
    },
    /// The work is handed over for review, or reviewed and waiting to land: `in_review`, as
    /// `steprail work review`.
    Review {
        /// The branch.
        #[schemars(regex(pattern = r"^\S+$"))]
        branch: String,
        /// The review round, from 1, shown to people and not judged.
        #[schemars(range(min = 1))]
        round: Option<u32>,
        /// The `http` or `https` URL of the pull request under review.
        #[schemars(regex(pattern = r"^https?://\S+$"))]
        pull_request: Option<String>,
        /// One line for the people following the issue.
        #[schemars(regex(pattern = r"^[^\r\n]*\S[^\r\n]*$"))]
        message: Option<String>,
        /// The commit under review.
        #[schemars(regex(pattern = r"^\S+$"))]
        commit: Option<String>,
    },
    /// The work waits on other issues or on what the message says: `blocked`, as
    /// `steprail work wait`.
    Waiting {
        /// The branch.
        #[schemars(regex(pattern = r"^\S+$"))]
        branch: String,
        /// What it waits on, in one line.
        #[schemars(regex(pattern = r"^[^\r\n]*\S[^\r\n]*$"))]
        message: String,
        /// The keys of the issues it waits on, which become its blockers.
        #[serde(default)]
        #[schemars(inner(regex(pattern = r"^\S+$")))]
        on: Vec<String>,
        /// The commit the line is about.
        #[schemars(regex(pattern = r"^\S+$"))]
        commit: Option<String>,
    },
    /// The work landed: its snapshot and scope notices are withdrawn and it is moved to `done`, as
    /// `steprail work land`, which closes the issue of the roadmap item it goes under too once the
    /// roadmap no longer plans the item and every sub-issue of it is finished. Steprail trusts the
    /// answer, as it trusts a roadmap's `done`.
    Landed {
        /// The branch.
        #[schemars(regex(pattern = r"^\S+$"))]
        branch: String,
        /// The `http` or `https` URL of the pull request that landed it.
        #[schemars(regex(pattern = r"^https?://\S+$"))]
        pull_request: Option<String>,
        /// One line for the people following the issue.
        #[schemars(regex(pattern = r"^[^\r\n]*\S[^\r\n]*$"))]
        message: Option<String>,
        /// The commit that landed it.
        #[schemars(regex(pattern = r"^\S+$"))]
        commit: Option<String>,
    },
    /// The work was dropped, as git records: its snapshot and scope notices are withdrawn and it is
    /// moved to `cancelled`, as `steprail work drop`.
    Dropped {
        /// The branch.
        #[schemars(regex(pattern = r"^\S+$"))]
        branch: String,
        /// One line for the people following the issue.
        #[schemars(regex(pattern = r"^[^\r\n]*\S[^\r\n]*$"))]
        message: Option<String>,
        /// The commit that records it.
        #[schemars(regex(pattern = r"^\S+$"))]
        commit: Option<String>,
    },
    /// The repository cannot tell, as for a branch this checkout does not have: nothing is written,
    /// so the issue stays as people or another checkout left it.
    Unknown {
        /// The branch.
        #[schemars(regex(pattern = r"^\S+$"))]
        branch: String,
    },
}

impl BranchFact {
    /// Its branch.
    #[must_use]
    pub fn branch(&self) -> &str {
        match self {
            Self::Working { branch, .. }
            | Self::Review { branch, .. }
            | Self::Waiting { branch, .. }
            | Self::Landed { branch, .. }
            | Self::Dropped { branch, .. }
            | Self::Unknown { branch } => branch,
        }
    }

    fn problems(&self) -> Vec<String> {
        let branch = self.branch();
        let mut problems = Vec::new();
        if !is_word(branch) {
            problems.push(format!(
                "the branch {branch:?} is empty or holds whitespace"
            ));
        }
        let (message, commit, pull_request, on): (Option<&str>, _, _, &[String]) = match self {
            Self::Working {
                message, commit, ..
            }
            | Self::Dropped {
                message, commit, ..
            } => (message.as_deref(), commit.as_deref(), None, &[]),
            Self::Review {
                round,
                pull_request,
                message,
                commit,
                ..
            } => {
                if *round == Some(0) {
                    problems.push(format!("`{branch}` has the round 0; rounds count from 1"));
                }
                (
                    message.as_deref(),
                    commit.as_deref(),
                    pull_request.as_deref(),
                    &[],
                )
            }
            Self::Waiting {
                message,
                on,
                commit,
                ..
            } => (Some(message.as_str()), commit.as_deref(), None, on),
            Self::Landed {
                pull_request,
                message,
                commit,
                ..
            } => (
                message.as_deref(),
                commit.as_deref(),
                pull_request.as_deref(),
                &[],
            ),
            Self::Unknown { .. } => (None, None, None, &[]),
        };
        if message.is_some_and(|line| line.trim().is_empty() || line.contains(['\r', '\n'])) {
            problems.push(format!(
                "`{branch}` has a message that is blank or more than one line"
            ));
        }
        if let Some(commit) = commit.filter(|commit| !is_word(commit)) {
            problems.push(format!(
                "`{branch}` has the commit {commit:?}, which is empty or holds whitespace"
            ));
        }
        if let Some(url) = pull_request.filter(|url| {
            !url.strip_prefix("https://")
                .or_else(|| url.strip_prefix("http://"))
                .is_some_and(is_word)
        }) {
            problems.push(format!(
                "`{branch}` has the pull request {url:?}, which is not an http or https URL"
            ));
        }
        problems.extend(
            on.iter().filter(|key| !is_word(key)).map(|key| {
                format!("`{branch}` waits on {key:?}, which is empty or holds whitespace")
            }),
        );
        problems
    }
}

/// Why a branches command's output cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum BranchFactsError {
    /// Not valid JSON, or not this shape. The message carries the location.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// `version` is absent or not an integer.
    #[error("`version` must be an integer; this Steprail reads version {reads}")]
    MissingVersion {
        /// The version this crate reads.
        reads: i64,
    },
    /// The output is in a version this crate does not read.
    #[error(
        "version {found} is not one this Steprail reads ({reads}); install the Steprail that reads it"
    )]
    UnsupportedVersion {
        /// The version printed.
        found: i64,
        /// The version this crate reads.
        reads: i64,
    },
    /// The entries break the format's rules. Every problem is listed.
    #[error("{}", .0.join("\n"))]
    Invalid(Vec<String>),
}

impl BranchFacts {
    /// The format version this crate reads, which names the rendered schema.
    pub const VERSION: i64 = 1;

    /// Parses and checks what a branches command printed. The version is read before anything else,
    /// so output in a newer version is reported as newer rather than as unknown fields. Whether it
    /// answers every branch it was given is for the caller, which knows them.
    ///
    /// # Errors
    ///
    /// Returns the JSON error with its location, a version this crate does not read, or every rule
    /// the entries break.
    pub fn parse(text: &str) -> Result<Self, BranchFactsError> {
        let versioned: Versioned = serde_json::from_str(text)?;
        match versioned
            .version
            .as_ref()
            .and_then(serde_json::Value::as_i64)
        {
            None => {
                return Err(BranchFactsError::MissingVersion {
                    reads: Self::VERSION,
                });
            }
            Some(found) if found != Self::VERSION => {
                return Err(BranchFactsError::UnsupportedVersion {
                    found,
                    reads: Self::VERSION,
                });
            }
            Some(_) => {}
        }
        let facts: Self = serde_json::from_str(text)?;
        let mut problems = Vec::new();
        let mut branches = BTreeSet::new();
        for fact in &facts.branches {
            problems.extend(fact.problems());
            let branch = fact.branch();
            if !branches.insert(branch) {
                problems.push(format!("`{branch}` is answered more than once"));
            }
        }
        if problems.is_empty() {
            Ok(facts)
        } else {
            Err(BranchFactsError::Invalid(problems))
        }
    }

    /// The JSON Schema of what a branches command prints, for the commands that print it.
    #[must_use]
    pub fn schema() -> schemars::Schema {
        schemars::schema_for!(Self)
    }

    /// The file name its schema is published under, in `contracts/` and among the step tools'
    /// resources.
    #[must_use]
    pub fn schema_file() -> String {
        format!("steprail-branches.v{}.schema.json", Self::VERSION)
    }
}

/// Only the version of what a branches command printed, read before the rest.
#[derive(Deserialize)]
struct Versioned {
    version: Option<serde_json::Value>,
}

/// Whether `text` is text without whitespace.
fn is_word(text: &str) -> bool {
    !text.is_empty() && !text.contains(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_version_is_read_first_and_every_broken_rule_is_listed() {
        for (text, refused) in [
            (r#"{"branches": []}"#, "`version` must be an integer"),
            (
                r#"{"version": 2, "branches": [{"state": "later"}]}"#,
                "version 2 is not one this Steprail reads (1)",
            ),
            (
                r#"{"version": 1, "branches": [{"state": "waiting", "branch": "a"}]}"#,
                "missing field `message`",
            ),
        ] {
            let error = BranchFacts::parse(text).unwrap_err().to_string();
            assert!(error.contains(refused), "{error}");
        }

        let broken = BranchFacts::parse(
            r#"{"version": 1, "branches": [
                {"state": "review", "branch": "a", "round": 0, "pull_request": "pr-12"},
                {"state": "waiting", "branch": "b", "message": "two\nlines", "on": ["APP 3"]},
                {"state": "unknown", "branch": "a"}
            ]}"#,
        )
        .unwrap_err()
        .to_string();
        assert_eq!(
            broken,
            [
                "`a` has the round 0; rounds count from 1",
                "`a` has the pull request \"pr-12\", which is not an http or https URL",
                "`b` has a message that is blank or more than one line",
                "`b` waits on \"APP 3\", which is empty or holds whitespace",
                "`a` is answered more than once",
            ]
            .join("\n")
        );

        let facts = BranchFacts::parse(
            r#"{"version": 1, "branches": [
                {"state": "landed", "branch": "feature/audit", "pull_request": "https://example.com/pr/12", "commit": "4b1c2e9"},
                {"state": "unknown", "branch": "feature/spike"}
            ]}"#,
        )
        .unwrap();
        assert_eq!(
            facts
                .branches
                .iter()
                .map(BranchFact::branch)
                .collect::<Vec<_>>(),
            ["feature/audit", "feature/spike"]
        );
    }
}
