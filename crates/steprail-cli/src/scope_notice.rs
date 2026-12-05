//! Scope notices: each publish compares the scopes of its issue's snapshot with those of the other
//! unfinished issues it is compared with, and tells each of them, on that issue, of the scopes the
//! two share. A publish posts only on the other issue, so the two publishes of a pair never post
//! the same notice twice, and a person is notified of what the other issue's work does rather than
//! of their own. A notice states when each issue first named each scope and claims nothing for
//! either. It opens with `/note`, so neither it nor an edit of it starts an agent's run.

use std::collections::BTreeSet;
use std::fmt::{self, Write as _};
use std::sync::Arc;

use jiff::Timestamp;
use steprail_multica::{
    Comment, CommentId, Issue, IssueId, IssueKey, Multica, MulticaError, TimelineEntry,
};

use crate::issue_comment;
use crate::marker;
use crate::sha256;
use crate::snapshot::{Notice, Published, Scope, Snapshot};

/// The marker kind that ends a scope notice.
const KIND: &str = "scope-notice";
/// The version of a scope notice marker's fields.
const VERSION: u32 = 0;

/// A scope two issues' snapshots both name, with when each first named it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SharedScope {
    pub(crate) scope: Scope,
    /// When this issue's snapshot first named it.
    pub(crate) here: Timestamp,
    /// When the other issue's snapshot first named it.
    pub(crate) there: Timestamp,
}

/// Another unfinished issue whose current snapshot names scopes this issue's does too.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sharing {
    pub(crate) key: IssueKey,
    pub(crate) scopes: Vec<SharedScope>,
}

/// What a publish did about its notice on another issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Act {
    /// Posted a notice of the scopes the two share.
    Told,
    /// Found a notice an earlier publish posted without recording it, and recorded it.
    Found,
    /// Replied in the notice's thread with the scopes the two newly share.
    Replied(BTreeSet<Scope>),
    /// Edited the notice to say it is withdrawn, since the two share no scope now.
    Withdrew,
    /// Stopped following a notice that is gone, or is on an issue no longer compared.
    Forgot,
    /// Stopped following the notice on an issue no longer compared, and replied under that issue's
    /// live notice on this one that it holds no more, since its publishes, which would withdraw
    /// it, have stopped.
    Ended,
}

/// Why a notice could not be posted or edited this time; the next publish tries again.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NoticeError {
    #[error(transparent)]
    Multica(#[from] MulticaError),
    #[error("Multica lists the notice {0} without the revision an edit must name")]
    NoRevision(CommentId),
    #[error("this issue's timeline, where its notice is, could not be read: {0}")]
    OwnTimeline(Arc<MulticaError>),
}

/// What a publish found and did about the scopes its issue shares with others.
#[derive(Debug, Default)]
pub(crate) struct Notices {
    pub(crate) sharing: Vec<Sharing>,
    pub(crate) done: Vec<(IssueKey, Act)>,
    pub(crate) failed: Vec<(IssueKey, NoticeError)>,
}

/// As a publish says it after what it published: a line for each issue that shares scopes and
/// for each notice it touched, each beginning with a line break.
impl fmt::Display for Notices {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for Sharing { key, scopes } in &self.sharing {
            let scopes: Vec<String> = scopes
                .iter()
                .map(|shared| {
                    format!(
                        "`{}` (first named here {}, there {})",
                        shared.scope,
                        time(shared.here),
                        time(shared.there)
                    )
                })
                .collect();
            write!(f, "\nShares scopes with {key}: {}.", scopes.join(", "))?;
        }
        for (key, act) in &self.done {
            match act {
                Act::Told => write!(
                    f,
                    "\nTold {key} on its issue of the scopes it shares with this one."
                ),
                Act::Found => write!(
                    f,
                    "\nFound the notice an earlier publish left on {key} and recorded it."
                ),
                Act::Replied(scopes) => {
                    let scopes: Vec<String> =
                        scopes.iter().map(|scope| format!("`{scope}`")).collect();
                    write!(
                        f,
                        "\nReplied under the notice on {key} with the scopes it newly shares: {}.",
                        scopes.join(", ")
                    )
                }
                Act::Withdrew => write!(
                    f,
                    "\nWithdrew the notice on {key}: the two share no scope now."
                ),
                Act::Forgot => write!(
                    f,
                    "\nStopped following the notice on {key}, which is gone or on an issue no longer compared."
                ),
                Act::Ended => write!(
                    f,
                    "\nStopped following the notice on {key}, an issue no longer compared, and replied under its notice here that it holds no more."
                ),
            }?;
        }
        for (key, error) in &self.failed {
            write!(
                f,
                "\nCould not bring the notice on {key} up to date, which the next publish tries again: {error}"
            )?;
        }
        Ok(())
    }
}

/// Compares `snapshot`, which this publish writes for `issue`, with the snapshots of `others`,
/// the unfinished issues `issue` is compared with, at `now`, and tells each of them on its issue
/// what they share, recording in `snapshot.told` each notice it posted and has not withdrawn: a
/// notice when there is none, a reply in its thread when they share scopes it did not tell, and
/// the notice withdrawn when they share none or the other's snapshot was removed. Sharing fewer
/// scopes is not told. An issue whose snapshot expired or cannot be read is left alone, since
/// what its checkout holds now is not known. A notice on an issue no longer among `others` is
/// forgotten unedited: that issue finished, was deleted or is no longer compared, and an edit
/// would bring it back to its people for nothing. Its own notice on `issue` then holds no more,
/// and nothing of its publishes will withdraw it, so a reply under it says so.
pub(crate) fn compare(
    multica: &Multica,
    issue: &Issue,
    snapshot: &mut Snapshot,
    others: &[Issue],
    now: Timestamp,
) -> Notices {
    let mut notices = Notices::default();
    for other in others.iter().filter(|other| other.id != issue.id) {
        let shared = match Published::of(other, now) {
            Published::Current(theirs) => shared(snapshot, &theirs),
            Published::None => Vec::new(),
            Published::Stale(_) | Published::Unreadable(_) => continue,
        };
        if !shared.is_empty() {
            notices.sharing.push(Sharing {
                key: other.key.clone(),
                scopes: shared.clone(),
            });
        }
        let told = snapshot.told.get(other.id.as_ref());
        let due = match told {
            None => !shared.is_empty(),
            Some(told) => {
                shared.is_empty()
                    || shared
                        .iter()
                        .any(|shared| !told.scopes.contains(&shared.scope))
            }
        };
        if !due {
            continue;
        }
        match settle(multica, issue, other, told.cloned(), &shared) {
            Ok((notice, act)) => {
                match notice {
                    Some(notice) => snapshot.told.insert(other.id.to_string(), notice),
                    None => snapshot.told.remove(other.id.as_ref()),
                };
                notices.done.push((other.key.clone(), act));
            }
            Err(error) => notices.failed.push((other.key.clone(), error)),
        }
    }
    end_uncompared(multica, issue, snapshot, others, &mut notices);
    notices
}

/// Forgets the notices `snapshot` records on issues that are not among `others`, replying first
/// under each such issue's live notice on `issue` that it holds no more. A notice whose reply could
/// not be posted stays recorded, so the next publish tries again.
fn end_uncompared(
    multica: &Multica,
    issue: &Issue,
    snapshot: &mut Snapshot,
    others: &[Issue],
    notices: &mut Notices,
) {
    let gone = uncompared(snapshot, others);
    if gone.is_empty() {
        return;
    }
    let timeline = match multica.timeline(&issue.id) {
        Ok(timeline) => timeline,
        Err(error) => {
            let error = Arc::new(error);
            for (_, key) in gone {
                notices
                    .failed
                    .push((key, NoticeError::OwnTimeline(Arc::clone(&error))));
            }
            return;
        }
    };
    for (id, key) in gone {
        let act = match live_notice(&timeline, &IssueId::from(id.as_str())) {
            None => Act::Forgot,
            Some(theirs) => match multica.comment_once(
                &issue.id,
                Some(&theirs.id),
                &ended(&key),
                &ended_key(&theirs.id),
            ) {
                Ok(_) => Act::Ended,
                Err(error) => {
                    notices.failed.push((key, error.into()));
                    continue;
                }
            },
        };
        snapshot.told.remove(&id);
        notices.done.push((key, act));
    }
}

/// The notices `snapshot` records on issues that are not among `others`: each issue's id and key.
fn uncompared(snapshot: &Snapshot, others: &[Issue]) -> Vec<(String, IssueKey)> {
    let compared: BTreeSet<&str> = others.iter().map(|other| other.id.as_ref()).collect();
    snapshot
        .told
        .iter()
        .filter(|(id, _)| !compared.contains(id.as_str()))
        .map(|(id, notice)| (id.clone(), IssueKey::from(notice.key.as_str())))
        .collect()
}

/// Withdraws every notice `snapshot` records that is on one of `others`, the unfinished issues
/// `issue` is compared with, as the snapshot is about to be removed. Those on other issues are
/// forgotten unedited, as [`compare`] forgets them. What could not be withdrawn stays recorded.
pub(crate) fn withdraw_all(
    multica: &Multica,
    issue: &Issue,
    snapshot: &mut Snapshot,
    others: &[Issue],
) -> Notices {
    let mut notices = Notices::default();
    for other in others.iter().filter(|other| other.id != issue.id) {
        let Some(told) = snapshot.told.get(other.id.as_ref()).cloned() else {
            continue;
        };
        match settle(multica, issue, other, Some(told), &[]) {
            Ok((_, act)) => {
                snapshot.told.remove(other.id.as_ref());
                notices.done.push((other.key.clone(), act));
            }
            Err(error) => notices.failed.push((other.key.clone(), error)),
        }
    }
    forget_uncompared(snapshot, others, &mut notices);
    notices
}

/// Forgets, unedited, the notices `snapshot` records on issues that are not among `others`.
fn forget_uncompared(snapshot: &mut Snapshot, others: &[Issue], notices: &mut Notices) {
    for (id, key) in uncompared(snapshot, others) {
        snapshot.told.remove(&id);
        notices.done.push((key, Act::Forgot));
    }
}

/// The scopes `ours` and `theirs` both name, in order.
pub(crate) fn shared(ours: &Snapshot, theirs: &Snapshot) -> Vec<SharedScope> {
    ours.scopes
        .iter()
        .filter_map(|(scope, here)| {
            theirs.scopes.get(scope).map(|there| SharedScope {
                scope: scope.clone(),
                here: *here,
                there: *there,
            })
        })
        .collect()
}

/// Brings the notice `issue` keeps on `other` in line with the scopes they now share, reading
/// `other`'s timeline once: what the notice is after, and what was done. `told` is the notice
/// recorded, if any.
fn settle(
    multica: &Multica,
    issue: &Issue,
    other: &Issue,
    told: Option<Notice>,
    shared: &[SharedScope],
) -> Result<(Option<Notice>, Act), NoticeError> {
    let timeline = multica.timeline(&other.id)?;
    let live = told.and_then(|told| {
        comment_in(&timeline, &told.comment)
            .filter(|comment| !comment.deleted)
            .map(|comment| (told, comment))
    });
    let notice = |comment: &CommentId, scopes: BTreeSet<Scope>| Notice {
        key: other.key.to_string(),
        comment: comment.to_string(),
        scopes,
    };
    let all: BTreeSet<Scope> = shared.iter().map(|shared| shared.scope.clone()).collect();
    match live {
        Some((_, comment)) if shared.is_empty() => {
            let posted = comment
                .posted()
                .ok_or_else(|| NoticeError::NoRevision(comment.id.clone()))?;
            multica.comment_once(
                &other.id,
                Some(&comment.id),
                &withdrawal(issue),
                &withdrawal_key(&comment.id),
            )?;
            multica.update_comment(&posted, &withdrawn(issue))?;
            Ok((None, Act::Withdrew))
        }
        Some((mut told, _)) => {
            let new: Vec<SharedScope> = shared
                .iter()
                .filter(|shared| !told.scopes.contains(&shared.scope))
                .cloned()
                .collect();
            let scopes: BTreeSet<Scope> = new.iter().map(|new| new.scope.clone()).collect();
            let parent = CommentId::from(told.comment.as_str());
            multica.comment_once(
                &other.id,
                Some(&parent),
                &grown(issue, &new),
                &reply_key(&parent, &scopes),
            )?;
            told.scopes.extend(scopes.iter().cloned());
            Ok((Some(told), Act::Replied(scopes)))
        }
        None if shared.is_empty() => Ok((None, Act::Forgot)),
        None => {
            if let Some(found) = live_notice(&timeline, &issue.id) {
                return Ok((Some(notice(&found.id, all)), Act::Found));
            }
            let posted = multica.comment(&other.id, None, &told_of(issue, shared))?;
            Ok((Some(notice(&posted.id, all)), Act::Told))
        }
    }
}

/// The comment `id` among `timeline`'s.
fn comment_in<'a>(timeline: &'a [TimelineEntry], id: &str) -> Option<&'a Comment> {
    timeline.iter().find_map(|entry| match entry {
        TimelineEntry::Comment(comment) if comment.id.as_ref() == id => Some(comment),
        _ => None,
    })
}

/// The latest notice in `timeline` that `issue` keeps live there, which a publish posted and then
/// could not record.
fn live_notice<'a>(timeline: &'a [TimelineEntry], issue: &IssueId) -> Option<&'a Comment> {
    let issue = issue.to_string();
    timeline
        .iter()
        .rev()
        .filter_map(|entry| match entry {
            TimelineEntry::Comment(comment) if !comment.deleted => Some(comment),
            _ => None,
        })
        .find(|comment| {
            marker::last(&comment.content, KIND).is_some_and(|found| {
                marker::field(found.fields, "issue") == Some(issue.as_str())
                    && marker::field(found.fields, "state") == Some("live")
            })
        })
}

/// The idempotency key of the reply under `notice` that tells `scopes`, so a publish that posted
/// it and could not record it does not post it again.
fn reply_key(notice: &CommentId, scopes: &BTreeSet<Scope>) -> String {
    let mut text = format!("{KIND} reply {notice}");
    for scope in scopes {
        let _ = write!(text, "\n{scope}");
    }
    sha256::hex(text.as_bytes())
}

/// The idempotency key of the reply that withdraws `notice`, so a publish that posted it and could
/// not edit the notice does not post it again.
fn withdrawal_key(notice: &CommentId) -> String {
    sha256::hex(format!("{KIND} withdrawal {notice}").as_bytes())
}

/// The reply under `other`'s live notice on this issue, saying it holds no more.
fn ended(other: &IssueKey) -> String {
    format!(
        "{}그 이슈는 끝났거나 이 이슈와 더 비교하지 않는 이슈가 되었고, 그쪽의 게시가 이 알림을 거두지 않습니다.\n",
        issue_comment::opening(
            &issue_comment::note(&format!("{other}이 단 범위 알림은 더 성립하지 않습니다.")),
            &[]
        ),
    )
}

/// The idempotency key of the reply that says the notice `notice` holds no more.
fn ended_key(notice: &CommentId) -> String {
    sha256::hex(format!("{KIND} ended {notice}").as_bytes())
}

/// The notice telling another issue the scopes it shares with `issue`.
fn told_of(issue: &Issue, shared: &[SharedScope]) -> String {
    let this = &issue.key;
    format!(
        "{}{}\n범위는 저장소 계약의 `[scopes]` 명령이 각 checkout의 작업에서 낸 이름입니다. 처음 낸 때는 사실로만 적었고, 어느 쪽이 먼저 착지할지는 정하지 않습니다. 두 작업이 같은 것을 바꾸면, 조율한 결과를 플랜 리비전에 관계로 적습니다.\n\n{}",
        issue_comment::opening(
            &issue_comment::note(&format!(
                "{this}의 작업이 이 이슈와 같은 범위 {}개를 냅니다.",
                shared.len()
            )),
            &[]
        ),
        table(issue, shared),
        marker::block(
            KIND,
            &format!("version={VERSION} issue={} state=live", issue.id)
        ),
    )
}

/// The reply telling the scopes another issue newly shares with `issue`.
fn grown(issue: &Issue, new: &[SharedScope]) -> String {
    format!(
        "{}{}",
        issue_comment::opening(
            &issue_comment::note(&format!(
                "{}의 작업과 함께 내는 범위가 {}개 늘었습니다.",
                issue.key,
                new.len()
            )),
            &[]
        ),
        table(issue, new),
    )
}

/// What withdrawing the notice from `issue` says: the reply in the notice's thread, which reaches
/// the sessions that already read the notice since an edit is not a new comment, and the notice's
/// own text, without its marker.
fn withdrawal(issue: &Issue) -> String {
    format!(
        "{}지금 두 이슈의 게시가 함께 내는 범위가 없습니다.\n",
        issue_comment::opening(
            &issue_comment::note(&format!(
                "{}의 작업과 같은 범위를 낸다는 알림을 거둡니다.",
                issue.key
            )),
            &[]
        ),
    )
}

/// What a withdrawn notice from `issue` says.
fn withdrawn(issue: &Issue) -> String {
    format!(
        "{}\n{}",
        withdrawal(issue),
        marker::block(
            KIND,
            &format!("version={VERSION} issue={} state=withdrawn", issue.id)
        ),
    )
}

/// The shared scopes as a table, with when `issue` and the issue it is posted on first named each.
fn table(issue: &Issue, shared: &[SharedScope]) -> String {
    let mut text = format!(
        "| 범위 | [{}](mention://issue/{})에서 처음 낸 때 | 이 이슈에서 처음 낸 때 |\n|---|---|---|\n",
        issue.key, issue.id
    );
    for shared in shared {
        let _ = writeln!(
            text,
            "| `{}` | {} | {} |",
            shared.scope.to_string().replace('|', "\\|"),
            time(shared.here),
            time(shared.there)
        );
    }
    text
}

fn time(at: Timestamp) -> String {
    at.strftime("%Y-%m-%d %H:%M UTC").to_string()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    use serde_json::json;
    use steprail_multica::{MetadataValue, Priority, StatusKey};

    use super::*;
    use crate::git::CommitSha;
    use crate::snapshot::{CheckoutId, KEY, PathsShown, ScopesFrom};

    /// A `multica` that answers `issue timeline <id>` with `timeline-<id>.json`, or none, and
    /// posts or updates a comment by saving its content in `posted-<n>` or `updated-<id>`. Each
    /// call is appended to `calls`.
    const FAKE_MULTICA: &str = r#"#!/bin/sh
dir="$(dirname "$0")"
echo "$*" >> "$dir/calls"
case "$1 $2" in
  "issue timeline") cat "$dir/timeline-$3.json" 2>/dev/null || echo '[]' ;;
  "issue comment")
    case "$3" in
      add)
        n=$(( $(ls "$dir" | grep -c '^posted-') + 1 ))
        cat > "$dir/posted-$n"
        printf '{"id": "c-%s", "revision": 1}' "$n" ;;
      update)
        cat > "$dir/updated-$4"
        printf '{"id": "%s", "revision": %s}' "$4" "$(( $6 + 1 ))" ;;
    esac ;;
  *) echo "unexpected: $*" >&2; exit 1 ;;
esac
"#;

    fn fake(root: &Path) -> Multica {
        let path = root.join("multica");
        fs::write(&path, FAKE_MULTICA).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        Multica::new(path)
    }

    fn at(minute: i64) -> Timestamp {
        "2026-12-04T10:00:00Z".parse::<Timestamp>().unwrap()
            + jiff::SignedDuration::from_mins(minute)
    }

    fn scope(name: &str) -> Scope {
        Scope::of_line(name).unwrap().unwrap()
    }

    /// A snapshot holding until minute 20 that named `scopes` first at the minutes given.
    fn snapshot(scopes: &[(&str, i64)]) -> Snapshot {
        Snapshot {
            checkout: CheckoutId::kept("c1".to_owned()),
            published_at: at(0),
            valid_until: at(20),
            base: CommitSha::from_hex(&"a".repeat(40)),
            scopes: scopes
                .iter()
                .map(|(name, minute)| (scope(name), at(*minute)))
                .collect(),
            scopes_from: ScopesFrom::Command,
            paths: Vec::new(),
            paths_total: 0,
            paths_shown: PathsShown::Listed,
            handed_over: BTreeSet::new(),
            told: BTreeMap::new(),
        }
    }

    fn issue(number: u32, published: Option<&Snapshot>) -> Issue {
        Issue {
            id: IssueId::from(format!("issue-{number}").as_str()),
            key: IssueKey::from(format!("APP-{number}").as_str()),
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
            metadata: published
                .map(|published| {
                    (
                        KEY.to_owned(),
                        MetadataValue::String(serde_json::to_string(published).unwrap()),
                    )
                })
                .into_iter()
                .collect(),
        }
    }

    fn calls(root: &Path) -> String {
        fs::read_to_string(root.join("calls")).unwrap_or_default()
    }

    /// `issue-3`'s timeline holding `comments`: id, content and revision.
    fn timeline(root: &Path, comments: &[(&str, &str, u64)]) {
        let entries: Vec<_> = comments
            .iter()
            .map(|(id, content, revision)| {
                json!({"type": "comment", "id": id, "actor_type": "member", "actor_id": "u1",
                    "created_at": "2026-12-04T10:00:00Z", "updated_at": "2026-12-04T10:00:00Z",
                    "content": content, "revision": revision})
            })
            .collect();
        fs::write(
            root.join("timeline-issue-3.json"),
            serde_json::to_string(&entries).unwrap(),
        )
        .unwrap();
    }

    /// Asserts that the last two calls withdrew the notice `c-1` by a reply in its thread, which
    /// carries no marker, and then an edit of the notice.
    fn assert_withdrawn_by_a_reply_then_an_edit(root: &Path) {
        let withdrawing: Vec<String> = calls(root)
            .lines()
            .rev()
            .take(2)
            .map(str::to_owned)
            .collect();
        assert!(
            withdrawing[0].contains("comment update c-1 --expected-revision 1 ")
                && withdrawing[1].contains("--parent c-1")
                && withdrawing[1].contains("--idempotency-key "),
            "the notice was not withdrawn by a reply in its thread and then an edit: {withdrawing:?}"
        );
        let reply = fs::read_to_string(root.join("posted-3")).unwrap();
        assert!(
            reply.starts_with("/note APP-1의 작업과 같은 범위를 낸다는 알림을 거둡니다.\n")
                && !reply.contains("```steprail"),
            "{reply}"
        );
    }

    #[test]
    fn a_pair_is_told_once_replied_to_as_it_shares_more_and_withdrawn_when_it_shares_none() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let multica = fake(root);
        let this = issue(1, None);
        let mut ours = snapshot(&[("api:orders", 0), ("db:orders", 1)]);
        let theirs = |scopes: &[(&str, i64)]| [issue(3, Some(&snapshot(scopes)))];

        let notices = compare(
            &multica,
            &this,
            &mut ours,
            &theirs(&[("api:orders", 5)]),
            at(6),
        );
        assert_eq!(notices.done, [(IssueKey::from("APP-3"), Act::Told)]);
        assert_eq!(notices.sharing[0].scopes[0].there, at(5));
        let posted = fs::read_to_string(root.join("posted-1")).unwrap();
        assert!(
            posted.starts_with("/note APP-1의 작업이 이 이슈와 같은 범위 1개를 냅니다.\n\n| 범위 | [APP-1](mention://issue/issue-1)에서 처음 낸 때 | 이 이슈에서 처음 낸 때 |\n|---|---|---|\n| `api:orders` | 2026-12-04 10:00 UTC | 2026-12-04 10:05 UTC |\n")
                && posted.ends_with("scope-notice version=0 issue=issue-1 state=live\n```\n"),
            "{posted}"
        );
        assert_eq!(ours.told["issue-3"].comment, "c-1");
        timeline(root, &[("c-1", &posted, 1)]);

        let before = calls(root);
        compare(
            &multica,
            &this,
            &mut ours,
            &theirs(&[("api:orders", 5)]),
            at(7),
        );
        assert_eq!(calls(root), before, "an unchanged pair asked Multica");

        let both = theirs(&[("api:orders", 5), ("db:orders", 8)]);
        let notices = compare(&multica, &this, &mut ours, &both, at(9));
        assert_eq!(
            notices.done,
            [(
                IssueKey::from("APP-3"),
                Act::Replied([scope("db:orders")].into())
            )]
        );
        let reply = calls(root).lines().last().unwrap().to_owned();
        assert!(
            reply.contains("--parent c-1") && reply.contains("--idempotency-key "),
            "{reply}"
        );
        assert!(
            fs::read_to_string(root.join("posted-2"))
                .unwrap()
                .starts_with("/note APP-1의 작업과 함께 내는 범위가 1개 늘었습니다.\n"),
        );

        let before = calls(root);
        compare(
            &multica,
            &this,
            &mut ours,
            &theirs(&[("api:orders", 5)]),
            at(10),
        );
        assert_eq!(calls(root), before, "sharing fewer scopes was told");

        let notices = compare(
            &multica,
            &this,
            &mut ours,
            &theirs(&[("ui:cart", 5)]),
            at(11),
        );
        assert_eq!(notices.done, [(IssueKey::from("APP-3"), Act::Withdrew)]);
        assert_withdrawn_by_a_reply_then_an_edit(root);
        let withdrawn = fs::read_to_string(root.join("updated-c-1")).unwrap();
        assert!(
            withdrawn.starts_with("/note APP-1의 작업과 같은 범위를 낸다는 알림을 거둡니다.\n")
                && withdrawn.contains("state=withdrawn"),
            "{withdrawn}"
        );
        assert!(ours.told.is_empty());

        timeline(root, &[("c-1", &withdrawn, 2)]);
        let notices = compare(
            &multica,
            &this,
            &mut ours,
            &theirs(&[("api:orders", 5)]),
            at(12),
        );
        assert_eq!(notices.done, [(IssueKey::from("APP-3"), Act::Told)]);
        assert_eq!(ours.told["issue-3"].comment, "c-4");
    }

    #[test]
    fn an_expired_snapshot_is_left_alone_a_removed_one_withdraws_and_a_notice_left_unrecorded_is_found()
     {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let multica = fake(root);
        let this = issue(1, None);
        let mut ours = snapshot(&[("api:orders", 0)]);
        timeline(
            root,
            &[(
                "c-9",
                "/note APP-1 …\n```steprail\nscope-notice version=0 issue=issue-1 state=live\n```\n",
                4,
            )],
        );

        let found = compare(
            &multica,
            &this,
            &mut ours,
            &[issue(3, Some(&snapshot(&[("api:orders", 5)])))],
            at(6),
        );
        assert_eq!(found.done, [(IssueKey::from("APP-3"), Act::Found)]);
        assert_eq!(ours.told["issue-3"].comment, "c-9");
        assert!(!root.join("posted-1").exists());

        let before = calls(root);
        compare(
            &multica,
            &this,
            &mut ours,
            &[issue(3, Some(&snapshot(&[("ui:cart", 5)])))],
            at(30),
        );
        assert_eq!(calls(root), before, "an expired snapshot was compared");
        assert!(ours.told.contains_key("issue-3"));

        let removed = compare(&multica, &this, &mut ours, &[issue(3, None)], at(31));
        assert_eq!(removed.done, [(IssueKey::from("APP-3"), Act::Withdrew)]);
        assert!(calls(root).contains("comment update c-9 --expected-revision 4 "));
    }

    #[test]
    fn a_notice_on_an_issue_no_longer_compared_is_forgotten_unedited_its_own_notice_here_is_answered_and_a_deleted_one_is_told_again()
     {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let multica = fake(root);
        let this = issue(1, None);
        let mut ours = snapshot(&[("api:orders", 0), ("db:orders", 0)]);
        let notice = |comment: &str| Notice {
            key: "APP-3".to_owned(),
            comment: comment.to_owned(),
            scopes: [scope("api:orders")].into(),
        };
        ours.told.insert("issue-3".to_owned(), notice("c-gone"));

        let again = compare(
            &multica,
            &this,
            &mut ours,
            &[issue(
                3,
                Some(&snapshot(&[("api:orders", 5), ("db:orders", 5)])),
            )],
            at(6),
        );
        assert_eq!(again.done, [(IssueKey::from("APP-3"), Act::Told)]);
        assert!(
            fs::read_to_string(root.join("posted-1"))
                .unwrap()
                .contains("같은 범위 2개를"),
        );

        ours.told.insert(
            "issue-8".to_owned(),
            Notice {
                key: "APP-8".to_owned(),
                ..notice("c-7")
            },
        );
        fs::write(root.join("timeline-issue-1.json"), "not a timeline").unwrap();
        let unread = compare(&multica, &this, &mut ours, &[], at(7));
        assert_eq!(unread.done, []);
        assert_eq!(unread.failed.len(), 2, "{unread}");
        assert_eq!(
            ours.told.len(),
            2,
            "a notice whose issue's reply was not posted is kept for the next publish"
        );

        // APP-8's own notice on this issue, which its publishes no longer withdraw.
        fs::write(
            root.join("timeline-issue-1.json"),
            json!([{"type": "comment", "id": "c-8", "actor_type": "member", "actor_id": "u2",
                "created_at": "2026-12-04T10:00:00Z", "updated_at": "2026-12-04T10:00:00Z",
                "content": "/note APP-8 …\n```steprail\nscope-notice version=0 issue=issue-8 state=live\n```\n",
                "revision": 1}])
            .to_string(),
        )
        .unwrap();
        let before = calls(root);
        let forgotten = compare(&multica, &this, &mut ours, &[], at(7));
        assert_eq!(
            forgotten.done,
            [
                (IssueKey::from("APP-3"), Act::Forgot),
                (IssueKey::from("APP-8"), Act::Ended)
            ]
        );
        assert!(ours.told.is_empty());
        let made = calls(root)[before.len()..].to_owned();
        assert!(
            !made.contains("comment update"),
            "a notice no longer compared was edited: {made}"
        );
        assert_eq!(made.matches("issue comment add").count(), 1, "{made}");
        assert!(made.contains("issue comment add issue-1 ") && made.contains("--parent c-8"));
        assert!(
            fs::read_to_string(root.join("posted-2"))
                .unwrap()
                .starts_with("/note APP-8이 단 범위 알림은 더 성립하지 않습니다.")
        );
    }
}
