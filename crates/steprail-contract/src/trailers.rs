use schemars::JsonSchema;

/// The git trailers the step tools add to every commit they make, so git keeps which Multica issue
/// a commit belongs to, which plan revision it was made under when the issue has one, and which
/// Multica run made it when one did. Git places and parses them
/// (`git commit --trailer`, `git log --format=%(trailers:key=…)`), so a reader looks a trailer up
/// by its key and never by its place in the message.
#[derive(Debug, Clone, PartialEq, Eq, JsonSchema)]
#[schemars(title = "Steprail commit trailers")]
pub struct StepTrailers {
    /// The id of the Multica issue the commit belongs to. The id, not the key people read, since
    /// the id never changes.
    #[schemars(rename = "Steprail-Issue", extend("format" = "uuid"))]
    pub issue: String,
    /// The id of the comment holding the plan revision the commit was made under: the issue's
    /// latest when the commit was made. A commit on an issue with no plan revision has none.
    #[schemars(rename = "Steprail-Plan-Revision")]
    pub plan_revision: Option<String>,
    /// The id of the Multica run that made the commit. A commit a person's local session made has
    /// none.
    #[schemars(rename = "Steprail-Run")]
    pub run: Option<String>,
}

impl StepTrailers {
    /// The version of this format.
    pub const VERSION: i64 = 0;

    /// The key of the issue trailer.
    pub const ISSUE: &str = "Steprail-Issue";

    /// The key of the plan revision trailer.
    pub const PLAN_REVISION: &str = "Steprail-Plan-Revision";

    /// The key of the run trailer.
    pub const RUN: &str = "Steprail-Run";

    /// Each trailer as `Key: value`, in order, as `git commit --trailer` takes it.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![format!("{}: {}", Self::ISSUE, self.issue)];
        if let Some(plan_revision) = &self.plan_revision {
            lines.push(format!("{}: {plan_revision}", Self::PLAN_REVISION));
        }
        if let Some(run) = &self.run {
            lines.push(format!("{}: {run}", Self::RUN));
        }
        lines
    }

    /// The JSON Schema of the trailers as an object keyed by trailer, for tools that check commit
    /// messages.
    #[must_use]
    pub fn schema() -> schemars::Schema {
        schemars::schema_for!(Self)
    }
}
