//! Scope notices: each publish compares the scopes of its issue's snapshot with those of the other
//! unfinished issues it is compared with, and tells each of them, on that issue, of the scopes the
//! two share. A publish posts only on the other issue, so the two publishes of a pair never post
//! the same notice twice, and a person is notified of what the other issue's work does rather than
//! of their own. A notice states when each issue first named each scope and claims nothing for
//! either. It opens with `/note`, so it starts no agent's run, and it changes only by replies and by
//! its thread's resolution, which any member may make.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Write as _};
use std::sync::Arc;

use jiff::Timestamp;
use steprail_contract as contract;
use steprail_multica::{
    Comment, CommentId, Issue, IssueId, IssueKey, Multica, MulticaError, TimelineEntry,
};

use crate::in_zone::{self, InZone};
use crate::issue_comment;
use crate::marker;
use crate::planned_scopes::Planned;
use crate::sha256;
use crate::snapshot::{Notice, Published, Scope, Snapshot};

/// The marker kind that ends a scope notice.
const KIND: &str = "scope-notice";
/// The version of a scope notice marker's fields.
const VERSION: u32 = 0;

/// How an issue names a scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Naming {
    /// Its checkout's work changed what the scope names, as its current snapshot says.
    Changed,
    /// It declared the scope planned, before changing it.
    Planned,
}

/// When an issue first named a scope, and how it names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Named {
    pub(crate) at: Timestamp,
    pub(crate) how: Naming,
}

impl From<Naming> for contract::ScopeKind {
    fn from(naming: Naming) -> Self {
        match naming {
            Naming::Changed => Self::Changed,
            Naming::Planned => Self::Planned,
        }
    }
}

/// Its time, and that it is planned when it is.
impl fmt::Display for Named {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.how {
            Naming::Changed => write!(f, "{}", self.at),
            Naming::Planned => write!(f, "{} as planned", self.at),
        }
    }
}

impl Named {
    /// As a publish says it after "first named here" or "there": its time in `zone`, and that it
    /// is planned when it is.
    pub(crate) fn said(self, zone: &jiff::tz::TimeZone) -> String {
        match self.how {
            Naming::Changed => in_zone::time(self.at, zone),
            Naming::Planned => format!("{} as planned", in_zone::time(self.at, zone)),
        }
    }

    /// How a person reads it in a notice's table: its time, and that it is planned when it is.
    fn cell(self) -> String {
        match self.how {
            Naming::Changed => time(self.at),
            Naming::Planned => format!("{} (예정)", time(self.at)),
        }
    }
}

/// The scopes an issue names: those `snapshot`, its current snapshot, names, as changed, and its
/// `planned` scopes besides. A scope it both changed and planned is changed.
pub(crate) fn named(
    snapshot: Option<&Snapshot>,
    planned: Option<&BTreeMap<Scope, Timestamp>>,
) -> BTreeMap<Scope, Named> {
    let mut named: BTreeMap<Scope, Named> = planned
        .into_iter()
        .flatten()
        .map(|(scope, at)| {
            let how = Naming::Planned;
            (scope.clone(), Named { at: *at, how })
        })
        .collect();
    for (scope, at) in snapshot.into_iter().flat_map(|snapshot| &snapshot.scopes) {
        let how = Naming::Changed;
        named.insert(scope.clone(), Named { at: *at, how });
    }
    named
}

/// The scopes `other` names at `now`, or `None` when they are not known: its snapshot expired or
/// cannot be read, so what its checkout holds now is not known, or its planned scopes cannot be
/// read.
fn named_by(other: &Issue, now: Timestamp) -> Option<BTreeMap<Scope, Named>> {
    let snapshot = match Published::of(other, now) {
        Published::Current(snapshot) => Some(snapshot),
        Published::None => None,
        Published::Stale(_) | Published::Unreadable(_) => return None,
    };
    let planned = match Planned::of(other) {
        Planned::Declared(planned) => Some(planned.scopes),
        Planned::None => None,
        Planned::Unreadable(_) => return None,
    };
    Some(named(snapshot.as_ref(), planned.as_ref()))
}

/// A scope two issues both name, with when and how each first named it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SharedScope {
    pub(crate) scope: Scope,
    /// How this issue names it.
    pub(crate) here: Named,
    /// How the other issue names it.
    pub(crate) there: Named,
}

/// Another unfinished issue that names scopes this issue names too.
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
    /// Replied in the notice's thread that the two share no scope now and resolved the thread, with
    /// any other notice this issue left live on that one.
    Withdrew,
    /// Stopped following a notice that is gone, or is on an issue no longer compared.
    Forgot,
    /// Stopped following the notice on an issue no longer compared, and replied under that issue's
    /// live notice on this one that it holds no more and resolved its thread, since its publishes,
    /// which would withdraw it, have stopped.
    Ended,
}

/// Why a notice could not be posted, replied to or resolved this time; the next publish tries again.
#[derive(Debug, thiserror::Error)]
pub(crate) enum NoticeError {
    #[error(transparent)]
    Multica(#[from] MulticaError),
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

impl Notices {
    /// As the publish report tells them.
    pub(crate) fn reported(&self) -> contract::NoticeReport {
        contract::NoticeReport {
            sharing: self
                .sharing
                .iter()
                .map(|sharing| contract::Sharing {
                    issue: sharing.key.to_string(),
                    scopes: sharing
                        .scopes
                        .iter()
                        .map(|shared| contract::SharedScope {
                            scope: shared.scope.to_string(),
                            here: shared.here.at,
                            here_kind: shared.here.how.into(),
                            there: shared.there.at,
                            there_kind: shared.there.how.into(),
                        })
                        .collect(),
                })
                .collect(),
            done: self
                .done
                .iter()
                .map(|(key, act)| contract::NoticeDone {
                    issue: key.to_string(),
                    act: match act {
                        Act::Told => contract::NoticeAct::Told,
                        Act::Found => contract::NoticeAct::Found,
                        Act::Replied(scopes) => contract::NoticeAct::Replied {
                            scopes: scopes.iter().map(ToString::to_string).collect(),
                        },
                        Act::Withdrew => contract::NoticeAct::Withdrew,
                        Act::Forgot => contract::NoticeAct::Forgot,
                        Act::Ended => contract::NoticeAct::Ended,
                    },
                })
                .collect(),
            failed: self
                .failed
                .iter()
                .map(|(key, error)| contract::NoticeFailed {
                    issue: key.to_string(),
                    error: error.to_string(),
                })
                .collect(),
        }
    }
}

/// As a publish says it after what it published: a line for each issue that shares scopes and
/// for each notice it touched, each beginning with a line break.
impl fmt::Display for InZone<'_, Notices> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for Sharing { key, scopes } in &self.what.sharing {
            let scopes: Vec<String> = scopes
                .iter()
                .map(|shared| {
                    format!(
                        "`{}` (first named here {}, there {})",
                        shared.scope,
                        shared.here.said(self.zone),
                        shared.there.said(self.zone)
                    )
                })
                .collect();
            write!(f, "\nShares scopes with {key}: {}.", scopes.join(", "))?;
        }
        for (key, act) in &self.what.done {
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
        for (key, error) in &self.what.failed {
            write!(
                f,
                "\nCould not bring the notice on {key} up to date, which the next publish tries again: {error}"
            )?;
        }
        Ok(())
    }
}

/// Writes into `snapshot`'s `telling` each of `others` that [`compare`] is about to post a new
/// notice on: one that names scopes `issue` names, by `snapshot` or its planned scopes, and that
/// `snapshot` records neither a notice on nor an intent to tell. Returns whether it wrote any, in
/// which case the publish writes the snapshot before comparing, so that a notice posted and then
/// not recorded is still looked for.
pub(crate) fn intend(
    issue: &Issue,
    snapshot: &mut Snapshot,
    others: &[Issue],
    now: Timestamp,
) -> bool {
    let ours = named(Some(snapshot), Planned::of(issue).scopes());
    let mut intended = false;
    for other in others {
        let id = other.id.as_ref();
        if snapshot.told.contains_key(id) || snapshot.telling.contains_key(id) {
            continue;
        }
        if let Some(theirs) = named_by(other, now)
            && !shared(&ours, &theirs).is_empty()
        {
            snapshot
                .telling
                .insert(id.to_owned(), other.key.to_string());
            intended = true;
        }
    }
    intended
}

/// Compares the scopes `issue` names, by `snapshot`, which this publish writes for it, and by its
/// planned scopes, with those `others` name, the unfinished issues `issue` is compared with, at
/// `now`, and tells each of them on its issue what they share, recording in `snapshot.told` each notice it posted and has not withdrawn: a
/// notice when there is none, a reply in its thread when they share scopes it did not tell, and
/// the notice withdrawn when they share none. A notice changes
/// only by replies and its thread's resolution, which any member may make, so whoever publishes
/// the issue after the one who posted it can withdraw it. Sharing fewer scopes is not told, and nor
/// is a scope one of them planned that it now changed. An issue whose snapshot expired or whose
/// snapshot or planned scopes cannot be read is left alone, since what it names now is not known. A notice on an issue no longer among `others` is
/// forgotten unedited: that issue finished, was deleted or is no longer compared, and an edit
/// would bring it back to its people for nothing. Its own notice on `issue` then holds no more,
/// and nothing of its publishes will withdraw it, so a reply under it says so. An issue
/// `snapshot.telling` names has its thread read for a notice this issue left unrecorded, which is
/// recorded while they share scopes and withdrawn once they share none.
pub(crate) fn compare(
    multica: &Multica,
    issue: &Issue,
    snapshot: &mut Snapshot,
    others: &[Issue],
    now: Timestamp,
) -> Notices {
    let mut notices = Notices::default();
    let ours = named(Some(snapshot), Planned::of(issue).scopes());
    for other in others.iter().filter(|other| other.id != issue.id) {
        let Some(theirs) = named_by(other, now) else {
            continue;
        };
        let shared = shared(&ours, &theirs);
        if !shared.is_empty() {
            notices.sharing.push(Sharing {
                key: other.key.clone(),
                scopes: shared.clone(),
            });
        }
        let told = snapshot.told.get(other.id.as_ref());
        let due = snapshot.telling.contains_key(other.id.as_ref())
            || match told {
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
                snapshot.telling.remove(other.id.as_ref());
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
    let gone = uncompared(&snapshot.told, &snapshot.telling, others);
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
        let theirs = live_notices(&timeline, &IssueId::from(id.as_str()));
        let ending = theirs.iter().try_for_each(|theirs| {
            multica.comment_once(
                &issue.id,
                Some(&theirs.id),
                &ended(&key),
                &ended_key(&theirs.id),
            )?;
            multica.resolve_comment(&theirs.id)
        });
        if let Err(error) = ending {
            notices.failed.push((key, error.into()));
            continue;
        }
        snapshot.told.remove(&id);
        snapshot.telling.remove(&id);
        let act = if theirs.is_empty() {
            Act::Forgot
        } else {
            Act::Ended
        };
        notices.done.push((key, act));
    }
}

/// The issues that `told` records a notice on or `telling` names and that are not among `others`:
/// each issue's id and key.
fn uncompared(
    told: &BTreeMap<String, Notice>,
    telling: &BTreeMap<String, String>,
    others: &[Issue],
) -> Vec<(String, IssueKey)> {
    let compared: BTreeSet<&str> = others.iter().map(|other| other.id.as_ref()).collect();
    let mut recorded: BTreeMap<&str, &str> = telling
        .iter()
        .map(|(id, key)| (id.as_str(), key.as_str()))
        .collect();
    recorded.extend(
        told.iter()
            .map(|(id, notice)| (id.as_str(), notice.key.as_str())),
    );
    recorded
        .into_iter()
        .filter(|(id, _)| !compared.contains(id))
        .map(|(id, key)| (id.to_owned(), IssueKey::from(key)))
        .collect()
}

/// Withdraws every notice `issue` keeps live on one of `others`, the unfinished issues it is
/// compared with, as its snapshot is about to be removed: each one's thread is read, so a notice
/// `told` does not record is withdrawn too. Those `told` and `telling` name on other issues are
/// forgotten unedited, as [`compare`] forgets them. An issue whose notices could not be withdrawn
/// stays in `told`, or else in `telling`, for the next clear or publish to try again.
pub(crate) fn withdraw_all(
    multica: &Multica,
    issue: &Issue,
    told: &mut BTreeMap<String, Notice>,
    telling: &mut BTreeMap<String, String>,
    others: &[Issue],
) -> Notices {
    let mut notices = Notices::default();
    for other in others.iter().filter(|other| other.id != issue.id) {
        let id = other.id.as_ref();
        let recorded = told.get(id).cloned();
        let named = recorded.is_some() || telling.contains_key(id);
        match settle(multica, issue, other, recorded, &[]) {
            Ok((_, act)) => {
                told.remove(id);
                telling.remove(id);
                if named || act != Act::Forgot {
                    notices.done.push((other.key.clone(), act));
                }
            }
            Err(error) => {
                if !told.contains_key(id) {
                    telling.insert(id.to_owned(), other.key.to_string());
                }
                notices.failed.push((other.key.clone(), error));
            }
        }
    }
    for (id, key) in uncompared(told, telling, others) {
        told.remove(&id);
        telling.remove(&id);
        notices.done.push((key, Act::Forgot));
    }
    notices
}

/// The scopes `ours` and `theirs` both name, in order.
pub(crate) fn shared(
    ours: &BTreeMap<Scope, Named>,
    theirs: &BTreeMap<Scope, Named>,
) -> Vec<SharedScope> {
    ours.iter()
        .filter_map(|(scope, here)| {
            theirs.get(scope).map(|there| SharedScope {
                scope: scope.clone(),
                here: *here,
                there: *there,
            })
        })
        .collect()
}

/// Brings the notice `issue` keeps on `other` in line with the scopes they now share, reading
/// `other`'s timeline once: what the notice is after, and what was done. `told` is the notice
/// recorded, if any. Sharing none withdraws it together with any other notice of `issue` live
/// there, which two publishes posting at once before either recorded its own leave behind.
fn settle(
    multica: &Multica,
    issue: &Issue,
    other: &Issue,
    told: Option<Notice>,
    shared: &[SharedScope],
) -> Result<(Option<Notice>, Act), NoticeError> {
    let timeline = multica.timeline(&other.id)?;
    let recorded = told.filter(|told| {
        comment_in(&timeline, &told.comment).is_some_and(|comment| !comment.deleted)
    });
    let live = live_notices(&timeline, &issue.id);
    let notice = |comment: &CommentId, scopes: BTreeSet<Scope>| Notice {
        key: other.key.to_string(),
        comment: comment.to_string(),
        scopes,
    };
    let all: BTreeSet<Scope> = shared.iter().map(|shared| shared.scope.clone()).collect();
    if shared.is_empty() {
        let mut withdrawing: Vec<CommentId> = recorded
            .iter()
            .map(|told| CommentId::from(told.comment.as_str()))
            .collect();
        for comment in live {
            if !withdrawing.contains(&comment.id) {
                withdrawing.push(comment.id.clone());
            }
        }
        if withdrawing.is_empty() {
            return Ok((None, Act::Forgot));
        }
        for notice in &withdrawing {
            multica.comment_once(
                &other.id,
                Some(notice),
                &withdrawal(issue),
                &withdrawal_key(notice),
            )?;
            multica.resolve_comment(notice)?;
        }
        return Ok((None, Act::Withdrew));
    }
    let Some(mut told) = recorded else {
        if let Some(found) = live.first() {
            return Ok((Some(notice(&found.id, all)), Act::Found));
        }
        let posted = multica.comment(&other.id, None, &told_of(issue, shared))?;
        return Ok((Some(notice(&posted.id, all)), Act::Told));
    };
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

/// The comment `id` among `timeline`'s.
fn comment_in<'a>(timeline: &'a [TimelineEntry], id: &str) -> Option<&'a Comment> {
    timeline.iter().find_map(|entry| match entry {
        TimelineEntry::Comment(comment) if comment.id.as_ref() == id => Some(comment),
        _ => None,
    })
}

/// The notices in `timeline` that `issue` keeps live there, latest first: neither deleted nor
/// resolved, nor edited to withdrawn as notices once were. One a publish posted and then could not
/// record is found here, and so are two that publishes posting at once left.
fn live_notices<'a>(timeline: &'a [TimelineEntry], issue: &IssueId) -> Vec<&'a Comment> {
    let issue = issue.to_string();
    timeline
        .iter()
        .rev()
        .filter_map(|entry| match entry {
            TimelineEntry::Comment(comment) if !comment.deleted && !comment.resolved => {
                Some(comment)
            }
            _ => None,
        })
        .filter(|comment| {
            marker::last(&comment.content, KIND).is_some_and(|found| {
                marker::field(found.fields, "issue") == Some(issue.as_str())
                    && marker::field(found.fields, "state") == Some("live")
            })
        })
        .collect()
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
        "{}{}\n범위는 저장소 계약의 `[scopes]` 명령이 각 checkout의 작업에서 낸 이름이거나, 이슈가 착수 전에 선언한 예정 범위(표의 '예정')입니다. 처음 낸 때는 사실로만 적었고, 어느 쪽이 먼저 착지할지는 정하지 않습니다. 두 작업이 같은 것을 바꾸면, 조율한 결과를 플랜 리비전에 관계로 적습니다.\n\n함께 내는 범위가 늘면 이 스레드에 답글로 알리고, 하나도 함께 내지 않게 되면 알림을 거둔다는 답글을 달고 이 스레드를 해결합니다. 줄어든 범위는 알리지 않으므로, 표는 알린 때까지 함께 낸 범위입니다.\n\n{}",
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

/// What withdrawing the notice from `issue` says in the notice's thread before resolving it: a
/// reply, which reaches the sessions that already read the notice and the people following it.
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
            shared.here.cell(),
            shared.there.cell()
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

    /// A `multica` that answers `issue timeline <id>` with `timeline-<id>.json`, or none, unless
    /// `unreadable-<id>` is there, posts a comment by saving its content in `posted-<n>`, and
    /// resolves one. It refuses anything else, such as an edit. Each call is appended to `calls`.
    const FAKE_MULTICA: &str = r#"#!/bin/sh
dir="$(dirname "$0")"
echo "$*" >> "$dir/calls"
case "$1 $2 $3" in
  "issue timeline "*)
    [ -f "$dir/unreadable-$3" ] && { echo "unreadable" >&2; exit 1; }
    cat "$dir/timeline-$3.json" 2>/dev/null || echo '[]' ;;
  "issue comment add")
    n=$(( $(ls "$dir" | grep -c '^posted-') + 1 ))
    cat > "$dir/posted-$n"
    printf '{"id": "c-%s", "revision": 1}' "$n" ;;
  "issue comment resolve") printf '{"id": "%s"}' "$4" ;;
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
            telling: BTreeMap::new(),
        }
    }

    fn issue(number: u32, published: Option<&Snapshot>) -> Issue {
        Issue {
            id: IssueId::from(format!("issue-{number}").as_str()),
            key: IssueKey::from(format!("APP-{number}").as_str()),
            number: steprail_multica::IssueNumber::from(number),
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

    /// `issue-3`'s timeline holding `comments`: id, content and whether its thread is resolved on
    /// it.
    fn timeline(root: &Path, comments: &[(&str, &str, bool)]) {
        let entries: Vec<_> = comments
            .iter()
            .map(|(id, content, resolved)| {
                json!({"type": "comment", "id": id, "actor_type": "member", "actor_id": "u1",
                    "created_at": "2026-12-04T10:00:00Z", "updated_at": "2026-12-04T10:00:00Z",
                    "content": content, "revision": 1,
                    "resolved_at": resolved.then_some("2026-12-04T10:30:00Z")})
            })
            .collect();
        fs::write(
            root.join("timeline-issue-3.json"),
            serde_json::to_string(&entries).unwrap(),
        )
        .unwrap();
    }

    /// Asserts that `made`, calls in order, withdrew the notice `notice` from `APP-1` by a reply
    /// in its thread, which carries no marker, and then its thread resolved, and edited nothing.
    fn assert_withdrawn(root: &Path, made: &str, notice: &str) {
        let reply = made
            .lines()
            .position(|call| {
                let words: Vec<&str> = call.split(' ').collect();
                call.starts_with("issue comment add issue-3 ")
                    && words.windows(2).any(|pair| pair == ["--parent", notice])
                    && words.contains(&"--idempotency-key")
            })
            .unwrap_or_else(|| panic!("no reply under {notice}: {made}"));
        assert_eq!(
            made.lines().nth(reply + 1),
            Some(format!("issue comment resolve {notice} --output json").as_str()),
            "{notice} was not resolved after its reply: {made}"
        );
        assert!(
            !made.contains("comment update"),
            "a notice was edited: {made}"
        );
        let replies = fs::read_dir(root)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("posted-")
            })
            .max()
            .unwrap();
        let reply = fs::read_to_string(replies).unwrap();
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
        assert_eq!(notices.sharing[0].scopes[0].there.at, at(5));
        let posted = fs::read_to_string(root.join("posted-1")).unwrap();
        assert!(
            posted.starts_with("/note APP-1의 작업이 이 이슈와 같은 범위 1개를 냅니다.\n\n| 범위 | [APP-1](mention://issue/issue-1)에서 처음 낸 때 | 이 이슈에서 처음 낸 때 |\n|---|---|---|\n| `api:orders` | 2026-12-04 10:00 UTC | 2026-12-04 10:05 UTC |\n")
                && posted.ends_with("scope-notice version=0 issue=issue-1 state=live\n```\n"),
            "{posted}"
        );
        assert!(
            posted.contains("표는 알린 때까지 함께 낸 범위입니다."),
            "{posted}"
        );
        assert_eq!(ours.told["issue-3"].comment, "c-1");
        timeline(root, &[("c-1", &posted, false)]);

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

        let before = calls(root);
        let notices = compare(
            &multica,
            &this,
            &mut ours,
            &theirs(&[("ui:cart", 5)]),
            at(11),
        );
        assert_eq!(notices.done, [(IssueKey::from("APP-3"), Act::Withdrew)]);
        assert_withdrawn(root, &calls(root)[before.len()..], "c-1");
        assert!(ours.told.is_empty());

        timeline(root, &[("c-1", &posted, true)]);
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
                false,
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

        let before = calls(root);
        let removed = compare(&multica, &this, &mut ours, &[issue(3, None)], at(31));
        assert_eq!(removed.done, [(IssueKey::from("APP-3"), Act::Withdrew)]);
        assert_withdrawn(root, &calls(root)[before.len()..], "c-9");
    }

    #[test]
    fn a_notice_set_out_to_be_posted_is_looked_for_and_clear_withdraws_notices_nothing_records() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let multica = fake(root);
        let this = issue(1, None);
        let live = "/note …\n```steprail\nscope-notice version=0 issue=issue-1 state=live\n```\n";
        let mut ours = snapshot(&[("api:orders", 0)]);
        let sharing = issue(3, Some(&snapshot(&[("api:orders", 5)])));
        let telling_3 = BTreeMap::from([("issue-3".to_owned(), "APP-3".to_owned())]);

        assert!(intend(
            &this,
            &mut ours,
            std::slice::from_ref(&sharing),
            at(6)
        ));
        assert_eq!(ours.telling, telling_3);
        assert!(!intend(
            &this,
            &mut ours,
            std::slice::from_ref(&sharing),
            at(6)
        ));

        // The notice was posted and the snapshot recording it was not written; then the two parted.
        timeline(root, &[("c-9", live, false)]);
        let before = calls(root);
        let parted = compare(
            &multica,
            &this,
            &mut ours,
            &[issue(3, Some(&snapshot(&[("ui:cart", 5)])))],
            at(7),
        );
        assert_eq!(parted.done, [(IssueKey::from("APP-3"), Act::Withdrew)]);
        assert_withdrawn(root, &calls(root)[before.len()..], "c-9");
        assert!(ours.telling.is_empty() && ours.told.is_empty());

        timeline(root, &[("c-10", live, false)]);
        let (mut told, mut telling) = (BTreeMap::new(), BTreeMap::new());
        let before = calls(root);
        let cleared = withdraw_all(
            &multica,
            &this,
            &mut told,
            &mut telling,
            &[sharing.clone(), issue(4, None)],
        );
        assert_eq!(cleared.done, [(IssueKey::from("APP-3"), Act::Withdrew)]);
        assert_withdrawn(root, &calls(root)[before.len()..], "c-10");

        fs::write(root.join("unreadable-issue-3"), "").unwrap();
        let unread = withdraw_all(&multica, &this, &mut told, &mut telling, &[sharing]);
        assert_eq!(unread.failed.len(), 1);
        assert_eq!(telling, telling_3);
    }

    /// `issue` declaring `scopes` planned, each first at the minute given.
    fn planning(mut issue: Issue, scopes: &[(&str, i64)]) -> Issue {
        let planned = crate::planned_scopes::PlannedScopes {
            scopes: scopes
                .iter()
                .map(|(name, minute)| (scope(name), at(*minute)))
                .collect(),
        };
        issue.metadata.insert(
            crate::planned_scopes::KEY.to_owned(),
            MetadataValue::String(serde_json::to_string(&planned).unwrap()),
        );
        issue
    }

    #[test]
    fn an_issue_that_only_plans_a_scope_is_told_and_a_planned_scope_it_starts_changing_is_not_told_again()
     {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let multica = fake(root);
        let this = issue(1, None);
        let mut ours = snapshot(&[("api:orders", 0)]);

        let told = compare(
            &multica,
            &this,
            &mut ours,
            &[planning(issue(3, None), &[("api:orders", 2)])],
            at(6),
        );
        assert_eq!(told.done, [(IssueKey::from("APP-3"), Act::Told)]);
        let shared = &told.sharing[0].scopes[0];
        assert_eq!(
            (shared.here.how, shared.there),
            (
                Naming::Changed,
                Named {
                    at: at(2),
                    how: Naming::Planned
                }
            )
        );
        let notice = fs::read_to_string(root.join("posted-1")).unwrap();
        assert!(
            notice
                .contains("| `api:orders` | 2026-12-04 10:00 UTC | 2026-12-04 10:02 UTC (예정) |"),
            "{notice}"
        );

        let before = calls(root);
        let changing = planning(
            issue(3, Some(&snapshot(&[("api:orders", 7)]))),
            &[("api:orders", 2)],
        );
        let moved = compare(&multica, &this, &mut ours, &[changing], at(8));
        assert!(moved.done.is_empty(), "{:?}", moved.done);
        assert_eq!(moved.sharing[0].scopes[0].there.how, Naming::Changed);
        assert_eq!(
            calls(root),
            before,
            "a planned scope it started changing was told again"
        );

        timeline(
            root,
            &[(
                "c-1",
                "/note …\n```steprail\nscope-notice version=0 issue=issue-1 state=live\n```\n",
                false,
            )],
        );
        let dropped = compare(
            &multica,
            &this,
            &mut ours,
            &[planning(issue(3, None), &[])],
            at(9),
        );
        assert_eq!(dropped.done, [(IssueKey::from("APP-3"), Act::Withdrew)]);

        let mut ours = snapshot(&[]);
        let planner = planning(issue(1, None), &[("ui:cart", 1)]);
        let planned_here = compare(
            &multica,
            &planner,
            &mut ours,
            &[issue(4, Some(&snapshot(&[("ui:cart", 5)])))],
            at(10),
        );
        assert_eq!(planned_here.sharing[0].scopes[0].here.how, Naming::Planned);
    }

    #[test]
    fn sharing_nothing_withdraws_every_notice_left_live_and_a_resolved_one_is_not_found_live() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let multica = fake(root);
        let this = issue(1, None);
        let mut ours = snapshot(&[("api:orders", 0)]);
        let live = |issue: &str| {
            format!("/note …\n```steprail\nscope-notice version=0 issue={issue} state=live\n```\n")
        };
        ours.told.insert(
            "issue-3".to_owned(),
            Notice {
                key: "APP-3".to_owned(),
                comment: "c-1".to_owned(),
                scopes: [scope("api:orders")].into(),
            },
        );
        // c-2 is the notice a second publish of APP-1 posted at once with c-1, before either was
        // recorded; c-3 is one a person resolved, and c-4 is another issue's.
        timeline(
            root,
            &[
                ("c-1", &live("issue-1"), false),
                ("c-2", &live("issue-1"), false),
                ("c-3", &live("issue-1"), true),
                ("c-4", &live("issue-5"), false),
            ],
        );

        let withdrawn = compare(
            &multica,
            &this,
            &mut ours,
            &[issue(3, Some(&snapshot(&[("ui:cart", 5)])))],
            at(6),
        );
        assert_eq!(withdrawn.done, [(IssueKey::from("APP-3"), Act::Withdrew)]);
        let made = calls(root);
        assert_withdrawn(root, &made, "c-1");
        assert_withdrawn(root, &made, "c-2");
        assert!(
            !made.contains("c-3") && !made.contains("c-4"),
            "a notice that was not live, or not this issue's, was withdrawn: {made}"
        );
        assert!(ours.told.is_empty());

        timeline(
            root,
            &[
                ("c-1", &live("issue-1"), true),
                ("c-3", &live("issue-1"), true),
            ],
        );
        let told = compare(
            &multica,
            &this,
            &mut ours,
            &[issue(3, Some(&snapshot(&[("api:orders", 5)])))],
            at(7),
        );
        assert_eq!(told.done, [(IssueKey::from("APP-3"), Act::Told)]);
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
        assert_eq!(unread.failed.len(), 2, "{unread:?}");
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
            made.ends_with("issue comment resolve c-8 --output json\n"),
            "{made}"
        );
        assert!(
            fs::read_to_string(root.join("posted-2"))
                .unwrap()
                .starts_with("/note APP-8이 단 범위 알림은 더 성립하지 않습니다.")
        );
    }
}
