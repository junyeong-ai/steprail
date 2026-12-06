//! Planned scopes: the scopes an issue's work plans to touch, declared before it changes them and
//! kept in the issue's metadata. A snapshot says what a checkout changed and expires with it;
//! planned scopes say what the issue means to do and last until they are declared again. Anyone
//! can write an issue's metadata, so they are shown and told of, and nothing approves or refuses
//! by them.

use std::collections::{BTreeMap, BTreeSet};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use steprail_contract::{ScopePrefix, ScopesCommand};
use steprail_multica::{Issue, MetadataValue, Multica, MulticaError};

use crate::snapshot::{self, Scope};

/// The metadata key an issue keeps its planned scopes under.
pub(crate) const KEY: &str = "steprail.planned_scopes";
/// How long their JSON may be: what Multica's 8KB for an issue's metadata leaves beside the
/// snapshot, the branch and its repository, with room for other tools' keys.
const LIMIT: usize = 2048;

/// An issue's planned scopes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PlannedScopes {
    /// Each scope, with when the issue first declared it.
    pub(crate) scopes: BTreeMap<Scope, Timestamp>,
}

/// What an issue's metadata says of its planned scopes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Planned {
    /// It declares none.
    None,
    /// What it keeps under the key is not planned scopes.
    Unreadable(String),
    Declared(PlannedScopes),
}

impl Planned {
    pub(crate) fn of(issue: &Issue) -> Self {
        match issue.metadata.get(KEY) {
            None => Self::None,
            Some(MetadataValue::String(json)) => match serde_json::from_str(json) {
                Ok(planned) => Self::Declared(planned),
                Err(error) => Self::Unreadable(error.to_string()),
            },
            Some(_) => Self::Unreadable("it is not text".to_owned()),
        }
    }

    /// The scopes it declares, none when it declares none or cannot be read.
    pub(crate) fn scopes(&self) -> Option<&BTreeMap<Scope, Timestamp>> {
        match self {
            Self::Declared(planned) => Some(&planned.scopes),
            Self::None | Self::Unreadable(_) => None,
        }
    }
}

/// Why planned scopes were not declared.
#[derive(Debug, thiserror::Error)]
pub(crate) enum DeclareError {
    #[error("the planned scope {0}")]
    Invalid(String),
    #[error(
        "the contract at the base commit does not accept the planned scopes {}: a scope must begin with one of {}; nothing was declared",
        snapshot::quoted(scopes.iter().map(Scope::as_str)),
        snapshot::quoted(prefixes.iter().map(AsRef::as_ref))
    )]
    Outside {
        scopes: Vec<Scope>,
        prefixes: Vec<ScopePrefix>,
    },
    #[error(
        "the planned scopes take {0} bytes, more than the {LIMIT} an issue keeps; declare fewer"
    )]
    Oversized(usize),
    #[error(transparent)]
    Multica(#[from] MulticaError),
}

/// What declaring planned scopes did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Declared {
    /// The issue's planned scopes now, empty when the declaration removed them.
    pub(crate) scopes: BTreeMap<Scope, Timestamp>,
    /// Whether they changed, which alone is written.
    pub(crate) changed: bool,
}

/// The scopes `names` names, each a line's worth of text without whitespace, accepted by `command`,
/// the scopes command of the contract at the base commit.
pub(crate) fn scopes_of(
    names: &[String],
    command: Option<&ScopesCommand>,
) -> Result<BTreeSet<Scope>, DeclareError> {
    let mut scopes = BTreeSet::new();
    for name in names {
        match Scope::of_line(name).map_err(DeclareError::Invalid)? {
            Some(scope) => scopes.insert(scope),
            None => return Err(DeclareError::Invalid("is empty".to_owned())),
        };
    }
    match snapshot::unaccepted(&scopes, command) {
        Some((scopes, prefixes)) => Err(DeclareError::Outside { scopes, prefixes }),
        None => Ok(scopes),
    }
}

/// What declaring `scopes` as `issue`'s planned scopes at `now` makes them, in place of those it
/// declared before: each keeps when it was first declared, and none removes them.
pub(crate) fn declaring(issue: &Issue, scopes: BTreeSet<Scope>, now: Timestamp) -> Declared {
    let earlier = Planned::of(issue);
    let before = earlier.scopes();
    let declared: BTreeMap<Scope, Timestamp> = scopes
        .into_iter()
        .map(|scope| {
            let since = before
                .and_then(|before| before.get(&scope))
                .copied()
                .unwrap_or(now);
            (scope, since)
        })
        .collect();
    let changed = match (&earlier, declared.is_empty()) {
        (Planned::None, true) => false,
        (Planned::Declared(earlier), false) => earlier.scopes != declared,
        _ => true,
    };
    Declared {
        scopes: declared,
        changed,
    }
}

/// Declares `scopes` as `issue`'s planned scopes at `now`, as [`declaring`] makes them. Writes only
/// what changed.
pub(crate) fn declare(
    multica: &Multica,
    issue: &Issue,
    scopes: BTreeSet<Scope>,
    now: Timestamp,
) -> Result<Declared, DeclareError> {
    let declared = declaring(issue, scopes, now);
    if declared.changed {
        if declared.scopes.is_empty() {
            multica.delete_metadata(&issue.id, KEY)?;
        } else {
            let json = serde_json::to_string(&PlannedScopes {
                scopes: declared.scopes.clone(),
            })
            .expect("planned scopes are plain data");
            if json.len() > LIMIT {
                return Err(DeclareError::Oversized(json.len()));
            }
            multica.set_metadata(&issue.id, KEY, &json)?;
        }
    }
    Ok(declared)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use steprail_contract::RepoContract;
    use steprail_multica::{IssueId, IssueKey, IssueNumber, Priority, StatusKey};

    use super::*;

    /// A `multica` that appends each metadata write to `writes` as its verb and key.
    const FAKE_MULTICA: &str = r#"#!/bin/sh
echo "$3 $6" >> "$(dirname "$0")/writes"
"#;

    fn at(minute: i64) -> Timestamp {
        "2026-12-05T10:00:00Z".parse::<Timestamp>().unwrap()
            + jiff::SignedDuration::from_mins(minute)
    }

    fn issue(planned: Option<&str>) -> Issue {
        Issue {
            id: IssueId::from("issue-9"),
            key: IssueKey::from("APP-12"),
            number: IssueNumber::from(12),
            title: String::new(),
            description: String::new(),
            status: StatusKey::from("todo"),
            project: None,
            priority: Priority::None,
            assignee: None,
            parent: None,
            stage: None,
            blockers: Vec::new(),
            dependents: None,
            last_activity_at: None,
            metadata: planned
                .map(|json| (KEY.to_owned(), MetadataValue::String(json.to_owned())))
                .into_iter()
                .collect(),
        }
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn a_declaration_replaces_the_planned_scopes_keeps_when_each_was_first_declared_and_writes_only_a_change()
     {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("multica");
        fs::write(&path, FAKE_MULTICA).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        let multica = Multica::new(path);
        let writes = || fs::read_to_string(root.path().join("writes")).unwrap_or_default();

        let first = declare(
            &multica,
            &issue(None),
            scopes_of(&names(&["unit:x", "unit:y"]), None).unwrap(),
            at(0),
        )
        .unwrap();
        assert!(first.changed);
        assert_eq!(writes(), "set steprail.planned_scopes\n");
        let stored = serde_json::to_string(&PlannedScopes {
            scopes: first.scopes.clone(),
        })
        .unwrap();

        let again = declare(
            &multica,
            &issue(Some(&stored)),
            scopes_of(&names(&["unit:y", "unit:x"]), None).unwrap(),
            at(5),
        )
        .unwrap();
        assert!(!again.changed);
        assert_eq!(writes(), "set steprail.planned_scopes\n");

        let narrowed = declare(
            &multica,
            &issue(Some(&stored)),
            scopes_of(&names(&["unit:y", "unit:z"]), None).unwrap(),
            at(9),
        )
        .unwrap();
        let since: Vec<(&str, Timestamp)> = narrowed
            .scopes
            .iter()
            .map(|(scope, since)| (scope.as_str(), *since))
            .collect();
        assert_eq!(since, [("unit:y", at(0)), ("unit:z", at(9))]);

        let removed = declare(&multica, &issue(Some(&stored)), BTreeSet::new(), at(10)).unwrap();
        assert!(removed.changed && removed.scopes.is_empty());
        assert!(writes().ends_with("delete steprail.planned_scopes\n"));
        let nothing = declare(&multica, &issue(None), BTreeSet::new(), at(11)).unwrap();
        assert!(!nothing.changed);
    }

    #[test]
    fn a_declared_scope_is_held_to_the_rules_a_printed_one_is() {
        let contract =
            RepoContract::parse("version = 0\n[scopes]\nrun = \"true\"\nprefixes = [\"unit:\"]\n")
                .unwrap();
        let command = contract.scopes.as_ref();
        assert!(scopes_of(&names(&["unit:x"]), command).is_ok());
        let Err(refused @ DeclareError::Outside { .. }) =
            scopes_of(&names(&["unit:x", "api:orders"]), command)
        else {
            panic!("a scope outside the prefixes was declared");
        };
        assert_eq!(
            refused.to_string(),
            "the contract at the base commit does not accept the planned scopes `api:orders`: a scope must begin with one of `unit:`; nothing was declared"
        );
        assert!(matches!(
            scopes_of(&names(&["unit: x"]), command),
            Err(DeclareError::Invalid(_))
        ));
        assert!(matches!(
            scopes_of(&names(&[" "]), command),
            Err(DeclareError::Invalid(_))
        ));
    }
}
