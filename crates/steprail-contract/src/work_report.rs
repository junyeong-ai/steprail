use schemars::JsonSchema;
use serde::Serialize;

/// What `steprail work <verb> --format json` prints on its standard output: what one call did to
/// the issue the checkout's branch records. A call that could not read the checkout prints nothing
/// here and says why on its standard error. The exit status is 1 when the call failed, and 0
/// otherwise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(title = "Steprail work report")]
pub struct WorkReport {
    /// The version of this format.
    #[schemars(extend("const" = 1))]
    pub version: i64,
    /// What the call did.
    #[serde(flatten)]
    pub outcome: WorkOutcome,
}

impl WorkReport {
    /// The format version, which names the rendered schema.
    pub const VERSION: i64 = 1;

    /// The report of `outcome`.
    #[must_use]
    pub fn new(outcome: WorkOutcome) -> Self {
        Self {
            version: Self::VERSION,
            outcome,
        }
    }

    /// The JSON Schema of the report, for the tools that read it.
    #[must_use]
    pub fn schema() -> schemars::Schema {
        schemars::schema_for!(Self)
    }

    /// The file name its schema is published under, in `contracts/` and among the step tools'
    /// resources.
    #[must_use]
    pub fn schema_file() -> String {
        format!("steprail-work.v{}.schema.json", Self::VERSION)
    }
}

/// What a call did, by `outcome`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum WorkOutcome {
    /// `steprail work start` created the issue, in the status it asks for, and recorded the branch.
    Created {
        /// The issue, as the call left it.
        #[serde(flatten)]
        issue: WorkedIssue,
    },
    /// The issue moved from `from` to the status the verb asks for.
    Moved {
        /// The issue, as the call left it.
        #[serde(flatten)]
        issue: WorkedIssue,
        /// The status it was in.
        #[schemars(length(min = 1))]
        from: String,
    },
    /// The issue was in the status the verb asks for already, or the verb moves no status.
    Unchanged {
        /// The issue, as the call left it.
        #[serde(flatten)]
        issue: WorkedIssue,
    },
    /// The issue stays in its status, which the verb does not move it out of.
    Left {
        /// The issue, as the call left it.
        #[serde(flatten)]
        issue: WorkedIssue,
        /// The status the verb asks for.
        #[schemars(length(min = 1))]
        wanted: String,
        /// Why it stays.
        reason: LeftReason,
    },
    /// The call wrote nothing.
    Skipped(WorkSkip),
    /// The call could not do what it was asked; what it wrote before is in Multica.
    Failed {
        /// Why.
        #[schemars(length(min = 1))]
        error: String,
    },
}

/// The issue a call worked on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct WorkedIssue {
    /// Its key, such as `APP-12`.
    #[schemars(length(min = 1))]
    pub issue: String,
    /// The id of its project, or `null` when it has none.
    #[schemars(length(min = 1))]
    pub project: Option<String>,
    /// Its status once the call ended.
    #[schemars(length(min = 1))]
    pub status: String,
    /// Whether it holds the call's comment, left by the call or by an earlier one with the same
    /// values, since Multica keeps one comment for one idempotency key.
    pub commented: bool,
}

/// Why an issue stays in its status, by `reason`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LeftReason {
    /// It is in backlog: a member's move out of it is an approval.
    Backlog,
    /// Its project follows a workflow of its own, whose statuses mean what that workflow says.
    Workflow,
    /// It is finished or dropped.
    Ended,
    /// It is in a status the workspace's catalog does not hold.
    Unknown,
}

/// Why a call wrote nothing, by `reason`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum WorkSkip {
    /// A publish or another call holds the worktree.
    Busy,
    /// HEAD is on no branch.
    Detached,
    /// HEAD is on another branch than `--branch` names.
    OtherBranch {
        /// The branch `--branch` names.
        #[schemars(length(min = 1))]
        expected: String,
        /// The branch HEAD is on.
        #[schemars(length(min = 1))]
        current: String,
    },
    /// No issue records the branch in this repository; `steprail work start` links one.
    NoIssue {
        /// The branch.
        #[schemars(length(min = 1))]
        branch: String,
    },
    /// Several issues record the branch in this repository and all are finished, as when it was
    /// used again after each ended, so none of them is the branch's; `steprail work start` links
    /// the work on it now.
    SeveralFinished {
        /// The branch.
        #[schemars(length(min = 1))]
        branch: String,
        /// Their keys.
        #[schemars(length(min = 2), inner(length(min = 1)))]
        issues: Vec<String>,
    },
}
