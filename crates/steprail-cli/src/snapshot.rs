//! A snapshot: what a checkout last published of its issue's work, kept in the issue's metadata so
//! that work nobody pushed yet is seen beside other issues. `steprail publish` writes it; the work
//! in flight reads it. Anyone can write an issue's metadata, so a snapshot is shown and told of, and
//! nothing approves or refuses by it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};
use steprail_contract::{ScopePrefix, ScopesCommand};
use steprail_multica::{Issue, MetadataValue};

use crate::git::CommitSha;

/// The metadata key an issue keeps its snapshot under.
pub(crate) const KEY: &str = "steprail.snapshot";
/// How long a snapshot's JSON may be. Multica holds an issue's metadata to 8KB in all, and the rest
/// is left to the issue's branch and repository and to other tools' keys.
const LIMIT: usize = 4096;

/// One scope the repository's scopes command printed: text without whitespace.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Scope(String);

impl Scope {
    /// The scope a line printed by the scopes command names, or `None` for a line naming none.
    pub(crate) fn of_line(line: &str) -> Result<Option<Self>, String> {
        let scope = line.trim();
        if scope.is_empty() {
            return Ok(None);
        }
        if scope.contains(char::is_whitespace) {
            return Err(format!("`{scope}` holds whitespace, which a scope may not"));
        }
        Ok(Some(Self(scope.to_owned())))
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

/// Of `scopes`, those that begin with none of the prefixes `command`, the scopes command of the
/// contract at the base commit, declares, with those prefixes; `None` when it accepts them all, as
/// it does when it declares none or there is no command.
pub(crate) fn unaccepted(
    scopes: &BTreeSet<Scope>,
    command: Option<&ScopesCommand>,
) -> Option<(Vec<Scope>, Vec<ScopePrefix>)> {
    let command = command?;
    let prefixes = command.prefixes.as_ref()?;
    let outside: Vec<Scope> = scopes
        .iter()
        .filter(|scope| !command.accepts(scope.as_str()))
        .cloned()
        .collect();
    (!outside.is_empty()).then(|| (outside, prefixes.clone()))
}

/// Scopes as a sentence names them: each in backticks, joined by commas.
pub(crate) fn quoted<'a>(names: impl IntoIterator<Item = &'a str>) -> String {
    names
        .into_iter()
        .map(|name| format!("`{name}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

impl fmt::Display for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The clone a snapshot was published from: a random id the clone keeps in its git configuration.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct CheckoutId(String);

impl CheckoutId {
    /// The git configuration key a clone keeps its id under.
    pub(crate) const CONFIG: &str = "steprail.checkout";

    /// A new id, from 16 random bytes.
    pub(crate) fn new() -> Result<Self, getrandom::Error> {
        let mut bytes = [0_u8; 16];
        getrandom::fill(&mut bytes)?;
        Ok(Self(bytes.iter().fold(String::new(), |mut id, byte| {
            let _ = write!(id, "{byte:02x}");
            id
        })))
    }

    /// The id a clone's configuration holds.
    pub(crate) fn kept(id: String) -> Self {
        Self(id)
    }

    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

/// What a checkout published of its issue's work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Snapshot {
    /// The clone that published it, the only one that publishes the issue until it is handed over
    /// or it expires.
    pub(crate) checkout: CheckoutId,
    pub(crate) published_at: Timestamp,
    /// Until when it holds. After it, the checkout is not known to hold this work any more.
    pub(crate) valid_until: Timestamp,
    /// The base commit the paths are counted from.
    pub(crate) base: CommitSha,
    /// Each scope, with when this issue's snapshot first named it.
    pub(crate) scopes: BTreeMap<Scope, Timestamp>,
    /// What named the scopes. A snapshot of a checkout whose base commit's contract declares no
    /// scopes command names none, whatever its work holds.
    #[serde(default, skip_serializing_if = "ScopesFrom::is_command")]
    pub(crate) scopes_from: ScopesFrom,
    /// The paths the checkout changed since the base commit, in order, as many as fit, or none when
    /// its repository's contract withholds them.
    pub(crate) paths: Vec<String>,
    /// How many paths the checkout changed, those that did not fit or were withheld included.
    pub(crate) paths_total: usize,
    /// Whether the paths are listed or withheld by the repository's contract.
    #[serde(default, skip_serializing_if = "PathsShown::is_listed")]
    pub(crate) paths_shown: PathsShown,
    /// The clones the issue was taken over from, which publish it no more until they take it back.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) handed_over: BTreeSet<CheckoutId>,
    /// The scope notices this issue's publishes put on other issues and have not withdrawn, by
    /// the other issue's id.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) told: BTreeMap<String, Notice>,
    /// The other issues that may hold a live notice of this issue's that `told` does not record, by
    /// id, with their keys: a publish writes one here before it posts a new notice there, and a
    /// clear that could not read whether one is live there leaves it. The next publish or clear
    /// reads that issue's thread for it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) telling: BTreeMap<String, String>,
}

/// What named a snapshot's scopes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ScopesFrom {
    /// The scopes command of the contract at the base commit.
    #[default]
    Command,
    /// Nothing: the contract at the base commit declares no scopes command, or there is none.
    NoCommand,
}

impl ScopesFrom {
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's skip_serializing_if passes the field by reference"
    )]
    fn is_command(&self) -> bool {
        *self == Self::Command
    }
}

/// Whether a snapshot lists the paths its checkout changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PathsShown {
    #[default]
    Listed,
    /// None are listed, as the repository's contract keeps them out of snapshots: what the
    /// checkout changed is known only once it is pushed.
    Withheld,
}

impl PathsShown {
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's skip_serializing_if passes the field by reference"
    )]
    fn is_listed(&self) -> bool {
        *self == Self::Listed
    }
}

/// A scope notice on another issue: its comment, and every scope it and its replies told that
/// issue the two share.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Notice {
    /// The other issue's key, as what a publish says names it.
    pub(crate) key: String,
    pub(crate) comment: String,
    pub(crate) scopes: BTreeSet<Scope>,
}

/// A snapshot whose scopes and handed-over clones alone do not fit.
#[derive(Debug, thiserror::Error)]
#[error(
    "the snapshot's scopes, the clones it was handed over from and the issues it told or is telling of shared scopes take {size} bytes, more than the {LIMIT} a snapshot may; print fewer scopes"
)]
pub(crate) struct Oversized {
    size: usize,
}

impl Snapshot {
    /// The snapshot as Multica keeps it: its JSON, with as many of its paths, from the first, as
    /// fit in the limit, and the snapshot as written.
    pub(crate) fn fitted(mut self) -> Result<(Self, String), Oversized> {
        let all = std::mem::take(&mut self.paths);
        let with = |snapshot: &mut Self, kept: usize| {
            snapshot.paths = all[..kept].to_vec();
            serde_json::to_string(&*snapshot).expect("a snapshot is plain data")
        };
        let whole = with(&mut self, all.len());
        if whole.len() <= LIMIT {
            return Ok((self, whole));
        }
        let (mut fits, mut over) = (0, all.len());
        let bare = with(&mut self, 0);
        if bare.len() > LIMIT {
            return Err(Oversized { size: bare.len() });
        }
        while over - fits > 1 {
            let middle = fits + (over - fits) / 2;
            if with(&mut self, middle).len() <= LIMIT {
                fits = middle;
            } else {
                over = middle;
            }
        }
        let json = with(&mut self, fits);
        Ok((self, json))
    }

    /// Whether `other` says the same of the work: all but when each was published and until when
    /// it holds.
    pub(crate) fn same_work(&self, other: &Self) -> bool {
        self.checkout == other.checkout
            && self.base == other.base
            && self.scopes == other.scopes
            && self.scopes_from == other.scopes_from
            && self.paths == other.paths
            && self.paths_total == other.paths_total
            && self.paths_shown == other.paths_shown
            && self.handed_over == other.handed_over
            && self.told == other.told
            && self.telling == other.telling
    }

    /// Whether it holds for less than half of `valid_for` after `now`, so that a publish renews it.
    pub(crate) fn wants_renewal(&self, now: Timestamp, valid_for: SignedDuration) -> bool {
        self.valid_until.duration_since(now) < valid_for / 2
    }
}

/// What an issue's metadata says of its snapshot at a moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Published {
    /// It has none.
    None,
    /// What it keeps under the key is not a snapshot.
    Unreadable(String),
    /// It holds at that moment.
    Current(Snapshot),
    /// It expired before that moment.
    Stale(Snapshot),
}

impl Published {
    /// `issue`'s snapshot as it stands at `now`.
    pub(crate) fn of(issue: &Issue, now: Timestamp) -> Self {
        match issue.metadata.get(KEY) {
            None => Self::None,
            Some(MetadataValue::String(json)) => match serde_json::from_str::<Snapshot>(json) {
                Ok(snapshot) if snapshot.valid_until > now => Self::Current(snapshot),
                Ok(snapshot) => Self::Stale(snapshot),
                Err(error) => Self::Unreadable(error.to_string()),
            },
            Some(_) => Self::Unreadable("it is not text".to_owned()),
        }
    }

    /// The snapshot, current or stale.
    pub(crate) fn snapshot(&self) -> Option<&Snapshot> {
        match self {
            Self::Current(snapshot) | Self::Stale(snapshot) => Some(snapshot),
            Self::None | Self::Unreadable(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use steprail_multica::{IssueId, IssueKey, StatusKey};

    use super::*;

    fn at(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    fn snapshot(paths: Vec<String>) -> Snapshot {
        Snapshot {
            checkout: CheckoutId::kept("c1".to_owned()),
            published_at: at("2026-12-04T10:00:00Z"),
            valid_until: at("2026-12-04T10:20:00Z"),
            base: CommitSha::from_hex(&"a".repeat(40)),
            scopes: [(Scope("api:orders".to_owned()), at("2026-12-04T09:00:00Z"))].into(),
            scopes_from: ScopesFrom::Command,
            paths_total: paths.len(),
            paths,
            paths_shown: PathsShown::Listed,
            handed_over: BTreeSet::new(),
            told: BTreeMap::new(),
            telling: BTreeMap::new(),
        }
    }

    #[test]
    fn a_snapshot_keeps_the_first_paths_that_fit_and_counts_them_all() {
        let few = vec!["a.rs".to_owned(), "b.rs".to_owned()];
        let (written, json) = snapshot(few.clone()).fitted().unwrap();
        assert_eq!((written.paths, written.paths_total), (few, 2));
        assert!(json.len() <= LIMIT);

        let many: Vec<String> = (0..400)
            .map(|n| format!("src/module_{n:03}/file.rs"))
            .collect();
        let (written, json) = snapshot(many.clone()).fitted().unwrap();
        assert!(json.len() <= LIMIT, "{}", json.len());
        assert_eq!(written.paths_total, 400);
        assert_eq!(written.paths[..], many[..written.paths.len()]);
        let one_more = Snapshot {
            paths: many[..=written.paths.len()].to_vec(),
            ..written.clone()
        };
        assert!(serde_json::to_string(&one_more).unwrap().len() > LIMIT);

        let crowded = Snapshot {
            scopes: (0..300)
                .map(|n| (Scope(format!("scope-{n:04}")), at("2026-12-04T09:00:00Z")))
                .collect(),
            ..snapshot(Vec::new())
        };
        assert!(crowded.fitted().is_err());
    }

    #[test]
    fn a_snapshot_is_current_until_it_expires_and_unreadable_when_it_is_not_one() {
        let issue = |value: Option<MetadataValue>| Issue {
            id: IssueId::from("issue-9"),
            key: IssueKey::from("APP-12"),
            number: steprail_multica::IssueNumber::from(12),
            title: "Sign-in".to_owned(),
            description: String::new(),
            status: StatusKey::from("todo"),
            project: None,
            priority: steprail_multica::Priority::None,
            assignee: None,
            parent: None,
            stage: None,
            blockers: Vec::new(),
            dependents: None,
            last_activity_at: None,
            metadata: value
                .map(|value| (KEY.to_owned(), value))
                .into_iter()
                .collect(),
        };
        let (written, json) = snapshot(vec!["a.rs".to_owned()]).fitted().unwrap();
        let stored = issue(Some(MetadataValue::String(json)));
        assert_eq!(
            Published::of(&stored, at("2026-12-04T10:19:59Z")),
            Published::Current(written.clone())
        );
        assert_eq!(
            Published::of(&stored, at("2026-12-04T10:20:00Z")),
            Published::Stale(written)
        );
        assert_eq!(
            Published::of(&issue(None), at("2026-12-04T10:00:00Z")),
            Published::None
        );
        assert!(matches!(
            Published::of(
                &issue(Some(MetadataValue::String("{}".to_owned()))),
                at("2026-12-04T10:00:00Z")
            ),
            Published::Unreadable(_)
        ));
    }

    #[test]
    fn a_scope_is_a_line_without_whitespace() {
        assert_eq!(
            Scope::of_line("  api:orders \n").unwrap(),
            Some(Scope("api:orders".to_owned()))
        );
        assert_eq!(Scope::of_line("   ").unwrap(), None);
        assert!(Scope::of_line("api orders").is_err());
    }
}
