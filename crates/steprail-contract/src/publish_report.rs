use jiff::Timestamp;
use schemars::JsonSchema;
use serde::Serialize;

use crate::values::RFC_3339_PATTERN;

/// What `steprail publish --format json` prints on its standard output: what one publish did in
/// each worktree it was asked to publish. A publish that could try no worktree, such as one run
/// outside a git repository, or one with `--all` that could not read Multica, prints nothing here
/// and says why on its standard error. The exit status is 1 when a worktree failed or a scope
/// notice could not be brought up to date, and 0 otherwise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(title = "Steprail publish report")]
pub struct PublishReport {
    /// The version of this format.
    #[schemars(extend("const" = 1))]
    pub version: i64,
    /// Each worktree the publish was asked to publish: the current one, or with `--all` every
    /// worktree of the clone, in the order `git worktree list` gives them.
    pub worktrees: Vec<WorktreeReport>,
}

impl PublishReport {
    /// The format version, which names the rendered schema.
    pub const VERSION: i64 = 1;

    /// The report of `worktrees`.
    #[must_use]
    pub fn new(worktrees: Vec<WorktreeReport>) -> Self {
        Self {
            version: Self::VERSION,
            worktrees,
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
        format!("steprail-publish.v{}.schema.json", Self::VERSION)
    }
}

/// What one publish did in one worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct WorktreeReport {
    /// The worktree's root, as an absolute path.
    pub root: String,
    /// What was done there.
    #[serde(flatten)]
    pub outcome: WorktreeOutcome,
}

/// What a publish did in a worktree, by `outcome`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum WorktreeOutcome {
    /// The issue's snapshot was written.
    Published {
        /// The issue's key, such as `APP-12`.
        issue: String,
        /// When the snapshot stops holding, in RFC 3339.
        #[schemars(with = "String", extend("format" = "date-time", "pattern" = RFC_3339_PATTERN))]
        valid_until: Timestamp,
        /// The paths the work changed since its base commit.
        paths: PublishedPaths,
        /// The scopes the snapshot names.
        scopes: PublishedScopes,
        /// How many of the changed paths, at most `paths.total`, hold a line break in their names,
        /// which the scopes command, reading one path to a line, was not given.
        paths_with_line_breaks: usize,
        /// What the publish did about the scopes the issue shares with others.
        notices: NoticeReport,
    },
    /// The snapshot already says the same and holds long enough, so nothing was written.
    Unchanged {
        /// The issue's key.
        issue: String,
        /// When the snapshot stops holding, in RFC 3339.
        #[schemars(with = "String", extend("format" = "date-time", "pattern" = RFC_3339_PATTERN))]
        valid_until: Timestamp,
        /// As for `published`.
        paths_with_line_breaks: usize,
        /// As for `published`: the snapshots are compared on every publish, written or not.
        notices: NoticeReport,
    },
    /// The issue's snapshot was removed, with `--clear`.
    Cleared {
        /// The issue's key.
        issue: String,
        /// The scope notices it withdrew.
        notices: NoticeReport,
    },
    /// The issue's planned scopes were declared, with `--planned`.
    Planned {
        /// The issue's key.
        issue: String,
        /// Its planned scopes now, in order; none when the declaration removed them.
        scopes: Vec<String>,
        /// Whether they changed. Declaring the same scopes again writes nothing.
        changed: bool,
    },
    /// Nothing was published here, which a periodic publish meets on any branch.
    Skipped(Skip),
    /// The worktree could not be published.
    Failed {
        /// Why, as a person reads it.
        error: String,
    },
}

/// Why nothing was published in a worktree, by `reason`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(tag = "reason", rename_all = "snake_case")]
pub enum Skip {
    /// Another publish holds the worktree.
    Busy,
    /// HEAD is on no branch.
    Detached,
    /// HEAD is on another branch than `--branch` names.
    OtherBranch {
        /// The branch `--branch` names.
        expected: String,
        /// The branch HEAD is on.
        current: String,
    },
    /// No issue records the branch in this repository. `--issue <key>` records it for one.
    NoIssue {
        /// The branch.
        branch: String,
    },
    /// The branch is the base branch.
    BaseBranch {
        /// The branch.
        branch: String,
    },
    /// The issue is finished.
    Finished {
        /// The issue's key.
        issue: String,
    },
    /// Several issues record the branch and all are finished, as when it was used again after each
    /// ended, so none of them is the branch's. `--issue <key>` names the issue.
    SeveralFinished {
        /// The branch.
        branch: String,
        /// Their keys.
        issues: Vec<String>,
    },
    /// Another clone took the issue over from this one. `--take-over` takes it back.
    HandedOver {
        /// The issue's key.
        issue: String,
    },
    /// The worktree's directory is gone, though git still lists it.
    Gone,
}

/// The changed paths a snapshot holds, by `shown`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(tag = "shown", rename_all = "snake_case")]
pub enum PublishedPaths {
    /// The snapshot lists them, the first `listed` of `total` that fit.
    Listed {
        /// How many paths changed.
        total: usize,
        /// How many of them the snapshot lists, at most `total`.
        listed: usize,
    },
    /// The repository's contract keeps them out of snapshots, which count them only.
    Withheld {
        /// How many paths changed.
        total: usize,
    },
}

/// The scopes a snapshot names, by `from`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(tag = "from", rename_all = "snake_case")]
pub enum PublishedScopes {
    /// The repository's scopes command named them, none at all included.
    Command {
        /// The scopes, in order.
        names: Vec<String>,
    },
    /// The contract at the base commit declares no scopes command.
    NoCommand,
}

/// What a publish found and did about the scopes its issue shares with other unfinished issues.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, JsonSchema)]
pub struct NoticeReport {
    /// The issues whose current snapshots name scopes this issue's does, with those scopes.
    pub sharing: Vec<Sharing>,
    /// What the publish did about its notice on each issue it touched.
    pub done: Vec<NoticeDone>,
    /// The notices it could not bring up to date, which the next publish tries again.
    pub failed: Vec<NoticeFailed>,
}

/// Another unfinished issue whose current snapshot names scopes this issue's does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct Sharing {
    /// Its key.
    pub issue: String,
    /// The scopes both name.
    pub scopes: Vec<SharedScope>,
}

/// How an issue names a scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ScopeKind {
    /// Its checkout's work changed what the scope names, as its snapshot says.
    Changed,
    /// It declared the scope planned, before changing it.
    Planned,
}

/// A scope two issues both name, by their snapshots or their planned scopes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct SharedScope {
    /// The scope.
    pub scope: String,
    /// When this issue first named it, in RFC 3339.
    #[schemars(with = "String", extend("format" = "date-time", "pattern" = RFC_3339_PATTERN))]
    pub here: Timestamp,
    /// How this issue names it.
    pub here_kind: ScopeKind,
    /// When the other issue first named it, in RFC 3339.
    #[schemars(with = "String", extend("format" = "date-time", "pattern" = RFC_3339_PATTERN))]
    pub there: Timestamp,
    /// How the other issue names it.
    pub there_kind: ScopeKind,
}

/// What a publish did about its notice on one issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct NoticeDone {
    /// The issue the notice is on.
    pub issue: String,
    /// What was done.
    #[serde(flatten)]
    pub act: NoticeAct,
}

/// What a publish did about its notice on an issue, by `act`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(tag = "act", rename_all = "snake_case")]
pub enum NoticeAct {
    /// Posted a notice of the scopes the two share.
    Told,
    /// Found a notice an earlier publish posted without recording it, and recorded it.
    Found,
    /// Replied in the notice's thread with the scopes the two newly share.
    Replied {
        /// Those scopes.
        scopes: Vec<String>,
    },
    /// Withdrew the notice, since the two share no scope now.
    Withdrew,
    /// Stopped following a notice that is gone, or is on an issue no longer compared.
    Forgot,
    /// Stopped following the notice on an issue no longer compared, and answered that issue's
    /// live notice on this one that it holds no more.
    Ended,
}

/// A notice a publish could not bring up to date.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct NoticeFailed {
    /// The issue the notice is on.
    pub issue: String,
    /// Why, as a person reads it.
    pub error: String,
}
