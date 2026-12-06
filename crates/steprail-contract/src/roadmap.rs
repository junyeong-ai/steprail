use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::Deserialize;

/// What a repository's roadmap command prints: every item its roadmap plans, and what became of
/// each item Steprail named to it that the roadmap no longer plans.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(title = "steprail roadmap items")]
pub struct RoadmapItems {
    /// One entry per key.
    pub items: Vec<RoadmapItem>,
}

/// One roadmap item, by its key.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
pub enum RoadmapItem {
    /// The roadmap plans it: its issue is created, or brought to it while the issue records no
    /// branch.
    Planned(PlannedItem),
    /// The roadmap finished it: its issue is moved to `done`.
    Done {
        /// The key it was given.
        #[schemars(regex(pattern = r"^\S+$"))]
        key: String,
    },
    /// The roadmap gave it up: its issue is moved to `cancelled`.
    Dropped {
        /// The key it was given.
        #[schemars(regex(pattern = r"^\S+$"))]
        key: String,
    },
    /// The roadmap no longer plans it, and the repository cannot tell whether it was done or
    /// dropped: its issue is left as it is, and the run says so.
    Unknown {
        /// The key it was given.
        #[schemars(regex(pattern = r"^\S+$"))]
        key: String,
    },
}

/// An item the roadmap plans.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PlannedItem {
    /// Its key, text without whitespace that the repository keeps while the item is on its
    /// roadmap: the item's issue is found by it.
    #[schemars(regex(pattern = r"^\S+$"))]
    pub key: String,
    /// The title of its issue, one line.
    #[schemars(regex(pattern = r"^[^\r\n]*\S[^\r\n]*$"))]
    pub title: String,
    /// The `http` or `https` URL of where the roadmap keeps it, which its issue links to as the
    /// place to change it.
    #[schemars(regex(pattern = r"^https?://\S+$"))]
    pub source: String,
    /// What it is for, in Markdown, which its issue's description shows.
    pub summary: Option<String>,
    /// The scopes its work plans to touch, kept as its issue's planned scopes: text without
    /// whitespace, each beginning with one of the prefixes `[scopes]` declares, if it declares any.
    #[serde(default)]
    #[schemars(inner(regex(pattern = r"^\S+$")))]
    pub scopes: Vec<String>,
    /// Other names the repository's tools know it by, such as the slug of the plan it belongs to,
    /// text without whitespace: `steprail work start --parent` finds the item by its key or by one
    /// of these.
    #[serde(default)]
    #[schemars(inner(regex(pattern = r"^\S+$")))]
    pub refs: Vec<String>,
}

impl RoadmapItem {
    /// Its key.
    #[must_use]
    pub fn key(&self) -> &str {
        match self {
            Self::Planned(item) => &item.key,
            Self::Done { key } | Self::Dropped { key } | Self::Unknown { key } => key,
        }
    }
}

/// Why a roadmap command's output cannot be used.
#[derive(Debug, thiserror::Error)]
pub enum RoadmapItemsError {
    /// Not valid JSON, or not this shape. The message carries the location.
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    /// The items break the format's rules. Every problem is listed.
    #[error("{}", .0.join("\n"))]
    Invalid(Vec<String>),
}

impl RoadmapItems {
    /// The format version, which names the rendered schema.
    pub const VERSION: i64 = 0;

    /// Parses and checks what a roadmap command printed. Whether it answers every key it was given
    /// and whether its scopes have the contract's prefixes is for the caller, which knows both.
    ///
    /// # Errors
    ///
    /// Returns the JSON error with its location, or every rule the items break.
    pub fn parse(text: &str) -> Result<Self, RoadmapItemsError> {
        let items: Self = serde_json::from_str(text)?;
        let mut problems = Vec::new();
        let mut keys = BTreeSet::new();
        for item in &items.items {
            let key = item.key();
            if !is_word(key) {
                problems.push(format!("the key {key:?} is empty or holds whitespace"));
            }
            if !keys.insert(key) {
                problems.push(format!("`{key}` is listed more than once"));
            }
            if let RoadmapItem::Planned(item) = item {
                problems.extend(item.problems());
            }
        }
        if problems.is_empty() {
            Ok(items)
        } else {
            Err(RoadmapItemsError::Invalid(problems))
        }
    }

    /// The JSON Schema of what a roadmap command prints, for the commands that print it.
    #[must_use]
    pub fn schema() -> schemars::Schema {
        schemars::schema_for!(Self)
    }

    /// The file name its schema is published under, in `contracts/` and among the step tools'
    /// resources.
    #[must_use]
    pub fn schema_file() -> String {
        format!("steprail-roadmap-items.v{}.schema.json", Self::VERSION)
    }
}

impl PlannedItem {
    fn problems(&self) -> Vec<String> {
        let key = &self.key;
        let mut problems = Vec::new();
        if self.title.trim().is_empty() || self.title.contains(['\r', '\n']) {
            problems.push(format!(
                "`{key}` has a title that is blank or more than one line"
            ));
        }
        let scheme = self
            .source
            .strip_prefix("https://")
            .or_else(|| self.source.strip_prefix("http://"));
        if !scheme.is_some_and(is_word) {
            problems.push(format!(
                "`{key}` has the source {:?}, which is not an http or https URL",
                self.source
            ));
        }
        for (field, words) in [("scope", &self.scopes), ("ref", &self.refs)] {
            problems.extend(words.iter().filter(|word| !is_word(word)).map(|word| {
                format!("`{key}` has the {field} {word:?}, which is empty or holds whitespace")
            }));
        }
        problems
    }
}

/// Whether `text` is text without whitespace.
fn is_word(text: &str) -> bool {
    !text.is_empty() && !text.contains(char::is_whitespace)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn items_are_told_apart_by_their_state_and_planned_ones_keep_what_their_issues_show() {
        let items = RoadmapItems::parse(
            r#"{"items": [
                {"state": "planned", "key": "sign-in", "title": "Sign-in", "source": "https://example.com/roadmap.md#sign-in",
                 "summary": "Let people sign in.", "scopes": ["api:auth"], "refs": ["plan-auth"]},
                {"state": "planned", "key": "reset", "title": "Reset", "source": "https://example.com/roadmap.md#reset"},
                {"state": "done", "key": "export"},
                {"state": "dropped", "key": "import"},
                {"state": "unknown", "key": "audit"}
            ]}"#,
        )
        .unwrap();
        let keys: Vec<&str> = items.items.iter().map(RoadmapItem::key).collect();
        assert_eq!(keys, ["sign-in", "reset", "export", "import", "audit"]);
        let RoadmapItem::Planned(reset) = &items.items[1] else {
            panic!("{:?}", items.items[1]);
        };
        assert_eq!(
            (
                reset.summary.as_deref(),
                reset.scopes.len(),
                reset.refs.len()
            ),
            (None, 0, 0)
        );
        assert!(matches!(items.items[4], RoadmapItem::Unknown { .. }));
    }

    #[test]
    fn items_that_break_the_format_are_refused_together_and_an_unknown_field_alone() {
        let Err(RoadmapItemsError::Invalid(problems)) = RoadmapItems::parse(
            r#"{"items": [
                {"state": "planned", "key": "sign in", "title": " ", "source": "ftp://example.com", "scopes": ["api: auth"], "refs": [""]},
                {"state": "done", "key": "export"},
                {"state": "dropped", "key": "export"}
            ]}"#,
        ) else {
            panic!("accepted");
        };
        assert_eq!(
            problems,
            [
                "the key \"sign in\" is empty or holds whitespace",
                "`sign in` has a title that is blank or more than one line",
                "`sign in` has the source \"ftp://example.com\", which is not an http or https URL",
                "`sign in` has the scope \"api: auth\", which is empty or holds whitespace",
                "`sign in` has the ref \"\", which is empty or holds whitespace",
                "`export` is listed more than once",
            ]
        );
        for unknown in [
            r#"{"items": [{"state": "done", "key": "export", "title": "Export"}]}"#,
            r#"{"items": [{"state": "planned", "key": "x", "title": "X", "source": "https://example.com", "owner": "kim"}]}"#,
            r#"{"items": [{"state": "started", "key": "x"}]}"#,
        ] {
            assert!(
                matches!(
                    RoadmapItems::parse(unknown),
                    Err(RoadmapItemsError::Json(_))
                ),
                "{unknown}"
            );
        }
    }
}
