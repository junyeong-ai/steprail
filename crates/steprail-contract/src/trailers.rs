use std::fmt;

use schemars::JsonSchema;

use crate::values::RFC_3339_PATTERN;

/// The git trailers the step tools add to every commit they make, so git keeps which Multica issue
/// a commit belongs to, which plan revision it was made under when the issue has one, who approved
/// that revision when the repository requires approval, and which Multica run made it when one
/// did. Each Multica object is named by its id, which never changes, and the issue, the revision
/// and the approval also by what people read without Multica. They are the message's last
/// paragraph, which git parses (`git log --format=%(trailers:key=…)`), so a reader looks a trailer
/// up by its key and never by its place in the message.
#[derive(Debug, Clone, PartialEq, Eq, JsonSchema)]
#[schemars(
    title = "Steprail commit trailers",
    extend("dependentRequired" = {
        "Steprail-Plan-Revision": ["Steprail-Plan-Revision-Number"],
        "Steprail-Plan-Revision-Number": ["Steprail-Plan-Revision"],
        "Steprail-Approved-By": ["Steprail-Plan-Revision", "Steprail-Approved-At", "Steprail-Approval"],
        "Steprail-Approved-At": ["Steprail-Plan-Revision", "Steprail-Approved-By", "Steprail-Approval"],
        "Steprail-Approval": ["Steprail-Plan-Revision", "Steprail-Approved-By", "Steprail-Approved-At"]
    })
)]
pub struct StepTrailers {
    /// The id of the Multica issue the commit belongs to.
    #[schemars(rename = "Steprail-Issue", extend("format" = "uuid"))]
    pub issue: String,
    /// The issue's key when the commit was made, such as `APP-12`.
    #[schemars(rename = "Steprail-Issue-Key")]
    pub issue_key: String,
    /// The plan revision the commit was made under: the issue's latest when the commit was made.
    /// A commit on an issue with no plan revision has none.
    #[schemars(flatten)]
    pub plan_revision: Option<PlanRevisionTrailers>,
    /// The id of the Multica run that made the commit. A commit a person's local session made has
    /// none.
    #[schemars(rename = "Steprail-Run")]
    pub run: Option<String>,
}

/// The plan revision a commit was made under.
#[derive(Debug, Clone, PartialEq, Eq, JsonSchema)]
pub struct PlanRevisionTrailers {
    /// The id of the comment holding the plan revision.
    #[schemars(rename = "Steprail-Plan-Revision")]
    pub comment: String,
    /// The plan revision's number on the issue, from 1.
    #[schemars(
        rename = "Steprail-Plan-Revision-Number",
        with = "String",
        extend("pattern" = "^[1-9][0-9]*$")
    )]
    pub number: u32,
    /// Its approval, when the repository contract requires one.
    #[schemars(flatten)]
    pub approval: Option<ApprovalTrailers>,
}

/// The approval of a plan revision, as the step tools judged it from the issue's timeline before
/// they made the commit. A copy for readers without Multica, not the approval itself: anyone can
/// write these trailers, so `Steprail-Approval` names the timeline activity to check them against.
#[derive(Debug, Clone, PartialEq, Eq, JsonSchema)]
pub struct ApprovalTrailers {
    /// The member who approved it: `Name <user id>`, or `<user id>` when Multica gives no name.
    #[schemars(rename = "Steprail-Approved-By", with = "String")]
    pub by: ApprovingMember,
    /// When they approved it, in RFC 3339.
    #[schemars(
        rename = "Steprail-Approved-At",
        with = "String",
        extend("format" = "date-time", "pattern" = RFC_3339_PATTERN)
    )]
    pub at: jiff::Timestamp,
    /// The id of the timeline activity that approved it: the member's move of the issue out of
    /// backlog.
    #[schemars(rename = "Steprail-Approval")]
    pub activity: String,
}

/// The member who approved a plan revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovingMember {
    /// Their name, as Multica shows it, when it gives one.
    pub name: Option<String>,
    /// Their Multica user id.
    pub user: String,
}

/// `Name <user id>`, or `<user id>` when there is no name. The name is put on one line without
/// angle brackets, so a reader finds the user id in the only pair of them.
impl fmt::Display for ApprovingMember {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = self
            .name
            .as_deref()
            .map(|name| {
                name.replace(['<', '>'], " ")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .filter(|name| !name.is_empty());
        match name {
            Some(name) => write!(f, "{name} <{}>", self.user),
            None => write!(f, "<{}>", self.user),
        }
    }
}

impl StepTrailers {
    /// The version of this format.
    pub const VERSION: i64 = 0;

    /// The key of the issue trailer.
    pub const ISSUE: &str = "Steprail-Issue";

    /// The key of the issue key trailer.
    pub const ISSUE_KEY: &str = "Steprail-Issue-Key";

    /// The key of the plan revision trailer.
    pub const PLAN_REVISION: &str = "Steprail-Plan-Revision";

    /// The key of the plan revision number trailer.
    pub const PLAN_REVISION_NUMBER: &str = "Steprail-Plan-Revision-Number";

    /// The key of the trailer naming who approved the plan revision.
    pub const APPROVED_BY: &str = "Steprail-Approved-By";

    /// The key of the trailer saying when the plan revision was approved.
    pub const APPROVED_AT: &str = "Steprail-Approved-At";

    /// The key of the approval trailer.
    pub const APPROVAL: &str = "Steprail-Approval";

    /// The key of the run trailer.
    pub const RUN: &str = "Steprail-Run";

    /// Each trailer as a `Key: value` line, in order.
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let mut lines = vec![
            format!("{}: {}", Self::ISSUE, self.issue),
            format!("{}: {}", Self::ISSUE_KEY, self.issue_key),
        ];
        if let Some(revision) = &self.plan_revision {
            lines.push(format!("{}: {}", Self::PLAN_REVISION, revision.comment));
            lines.push(format!(
                "{}: {}",
                Self::PLAN_REVISION_NUMBER,
                revision.number
            ));
            if let Some(approval) = &revision.approval {
                lines.push(format!("{}: {}", Self::APPROVED_BY, approval.by));
                lines.push(format!("{}: {}", Self::APPROVED_AT, approval.at));
                lines.push(format!("{}: {}", Self::APPROVAL, approval.activity));
            }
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

    /// The file name its schema is published under, in `contracts/` and among the step tools'
    /// resources.
    #[must_use]
    pub fn schema_file() -> String {
        format!("steprail-trailers.v{}.schema.json", Self::VERSION)
    }
}
