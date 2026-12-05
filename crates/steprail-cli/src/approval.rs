//! Whether the latest plan revision of an issue is approved: a member other than the identity the
//! step tools write as moved the issue out of backlog into a status that starts work, after the
//! revision was posted, and neither the revision nor the issue's description changed since.

use std::fmt;

use steprail_multica::{
    ActivityId, Actor, Issue, StatusCatalog, StatusChange, StatusKey, TimelineEntry, UserId,
};

use crate::plan_revision::{PlanRevision, Requirements, Sources};
use crate::writer::Writer;

/// The move that approved a plan revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Approved {
    /// The revision's number.
    pub(crate) number: u32,
    /// The member who approved it.
    pub(crate) user: UserId,
    /// Their name, as Multica shows it, when it gives one.
    pub(crate) name: Option<String>,
    /// When they moved the issue out of backlog.
    pub(crate) at: jiff::Timestamp,
    /// The timeline activity that records the move.
    pub(crate) activity: ActivityId,
}

impl Approved {
    /// Who approved it, as people read it: their name, or else their user id.
    pub(crate) fn by(&self) -> &str {
        self.name.as_deref().unwrap_or(self.user.as_ref())
    }
}

/// Why the latest plan revision is not approved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unapproved {
    /// The issue has no plan revision.
    NoRevision,
    /// The issue is in backlog: the revision awaits its move out, or the move was taken back.
    InBacklog { number: u32 },
    /// Nobody moved the issue out of backlog since the revision was posted.
    NotMovedOut { number: u32, status: StatusKey },
    /// The last move out of backlog went to a status that starts no work.
    NotForWork { number: u32, to: StatusKey },
    /// The last move out of backlog was made by the identity the step tools write as.
    ByWriter { number: u32 },
    /// The last move out of backlog was made by the member who posted the revision.
    ByAuthor { number: u32 },
    /// The last move out of backlog was made by an agent or by Multica.
    NotByMember { number: u32, by: Actor },
    /// The revision's comment changed after the approving move.
    Edited { number: u32, by: String },
    /// The issue's description changed after the revision was posted.
    RequirementsChanged { number: u32 },
    /// The repository's requirement sources changed after the revision was posted, or the revision
    /// records none.
    SourcesChanged { number: u32 },
}

/// Judges the latest of `revisions` against the status changes after it in `timeline`, and against
/// `sources`, the repository's requirement sources as they are now, when they were read; without
/// them the sources are not compared.
pub(crate) fn judge(
    timeline: &[TimelineEntry],
    revisions: &[PlanRevision],
    issue: &Issue,
    catalog: &StatusCatalog,
    writer: Option<&Writer>,
    sources: Option<&Sources>,
) -> Result<Approved, Unapproved> {
    let Some(revision) = revisions.last() else {
        return Err(Unapproved::NoRevision);
    };
    let number = revision.number;
    if issue.status.is_backlog() {
        return Err(Unapproved::InBacklog { number });
    }
    let after = timeline
        .iter()
        .position(|entry| matches!(entry, TimelineEntry::Comment(comment) if comment.id == revision.comment.id))
        .map_or(&[][..], |position| &timeline[position + 1..]);
    let Some(change) = after
        .iter()
        .filter_map(|entry| match entry {
            TimelineEntry::StatusChanged(change) => Some(change),
            TimelineEntry::Comment(_) => None,
        })
        .rfind(|change| change.from.is_backlog() && !change.to.is_backlog())
    else {
        return Err(Unapproved::NotMovedOut {
            number,
            status: issue.status.clone(),
        });
    };
    if !catalog.leaves_backlog_for_work(change) {
        return Err(Unapproved::NotForWork {
            number,
            to: change.to.clone(),
        });
    }
    let (user, name) = match &change.by {
        Actor::Member { user, .. } if writer == Some(&Writer::Member(user.clone())) => {
            return Err(Unapproved::ByWriter { number });
        }
        Actor::Member { user, .. } if matches!(&revision.comment.author, Actor::Member { user: author, .. } if author == user) =>
        {
            return Err(Unapproved::ByAuthor { number });
        }
        Actor::Member { user, name } => (user.clone(), name.clone()),
        other => {
            return Err(Unapproved::NotByMember {
                number,
                by: other.clone(),
            });
        }
    };
    let approved = Approved {
        number,
        user,
        name,
        at: change.at,
        activity: change.id.clone(),
    };
    if edited_after(revision, change) {
        return Err(Unapproved::Edited {
            number,
            by: approved.by().to_owned(),
        });
    }
    if Requirements::of(&issue.description) != revision.requirements {
        return Err(Unapproved::RequirementsChanged { number });
    }
    if sources.is_some_and(|now| revision.sources.as_ref() != Some(now)) {
        return Err(Unapproved::SourcesChanged { number });
    }
    Ok(approved)
}

/// Whether the revision's comment changed at or after the approving move. Multica keeps times to
/// the second, so a change in the same second counts as after.
fn edited_after(revision: &PlanRevision, change: &StatusChange) -> bool {
    let comment = &revision.comment;
    comment.updated_at != comment.created_at && comment.updated_at >= change.at
}

impl Unapproved {
    /// Why, as an issue comment or a Multica doc tells people, without the revision's number.
    pub(crate) fn in_korean(&self) -> String {
        match self {
            Self::NoRevision => "플랜 리비전이 없습니다".to_owned(),
            Self::InBacklog { .. } => "backlog에서 승인을 기다립니다".to_owned(),
            Self::NotMovedOut { status, .. } => {
                format!("리비전 뒤에 backlog에서 옮겨진 적이 없습니다(지금 `{status}`)")
            }
            Self::NotForWork { to, .. } => {
                format!("옮겨 간 status가 일을 시작하지 않습니다(`{to}`)")
            }
            Self::ByWriter { .. } => "단계 도구가 쓰는 신원이 직접 옮겼습니다".to_owned(),
            Self::ByAuthor { .. } => "리비전을 올린 사람이 직접 옮겼습니다".to_owned(),
            Self::NotByMember { .. } => "member가 아닌 쪽이 옮겼습니다".to_owned(),
            Self::Edited { by, .. } => {
                format!("승인 뒤에 리비전 댓글이 고쳐졌습니다(승인한 사람 {by})")
            }
            Self::RequirementsChanged { .. } => "리비전 뒤에 이슈 설명이 바뀌었습니다".to_owned(),
            Self::SourcesChanged { .. } => {
                "리비전 뒤에 저장소의 요구사항 출처가 바뀌었습니다".to_owned()
            }
        }
    }
}

impl fmt::Display for Unapproved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoRevision => f.write_str(
                "it has no plan revision, and steprail.toml wants each plan approved before its steps commit; post the plan with post_plan",
            ),
            Self::InBacklog { number } => write!(
                f,
                "plan revision {number} awaits approval: the issue is in backlog, and a member must move it out into a status that starts work"
            ),
            Self::NotMovedOut { number, status } => write!(
                f,
                "plan revision {number} awaits approval, but nobody moved the issue out of backlog since it was posted and it is in `{status}`; a member must move it to backlog and then out of it"
            ),
            Self::NotForWork { number, to } => write!(
                f,
                "plan revision {number} is not approved: the issue last left backlog for `{to}`, a status that starts no work"
            ),
            Self::ByWriter { number } => write!(
                f,
                "plan revision {number} is not approved: the issue was last moved out of backlog by the person this session writes to Multica as, which an agent could do too; a member other than them must move it"
            ),
            Self::ByAuthor { number } => write!(
                f,
                "plan revision {number} is not approved: the issue was last moved out of backlog by the member who posted it, and a plan is approved by someone other than its author; a member other than them must move it"
            ),
            Self::NotByMember { number, by } => write!(
                f,
                "plan revision {number} is not approved: the issue was last moved out of backlog by {}, not by a member",
                match by {
                    Actor::Agent(_) => "an agent",
                    Actor::System => "Multica",
                    Actor::Member { .. } | Actor::Other(_) => "something other than a member",
                }
            ),
            Self::Edited { number, by } => write!(
                f,
                "plan revision {number} was approved by {by}, but its comment changed after that; a member must move the issue to backlog and then out of it to approve the plan as it now reads, or post a different plan with post_plan"
            ),
            Self::RequirementsChanged { number } => write!(
                f,
                "the issue's description changed after plan revision {number} was posted, so its approval no longer holds; post a plan revision for the description as it is now"
            ),
            Self::SourcesChanged { number } => write!(
                f,
                "the repository's requirement sources changed after plan revision {number} was posted, or it records none, so its approval no longer holds; read the sources and post a plan revision for them as they are now"
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use steprail_multica::{AgentId, Comment, CommentId, IssueId, IssueKey, StatusCategory};

    use super::*;
    use crate::plan_revision::{self, PlanRevision};

    const DESCRIPTION: &str = "Sign in with Google.";

    fn at(minute: u32) -> jiff::Timestamp {
        format!("2026-11-29T10:{minute:02}:00Z").parse().unwrap()
    }

    fn member(user: &str) -> Actor {
        Actor::Member {
            user: UserId::from(user),
            name: Some(format!("{user}'s name")),
        }
    }

    fn moved(by: Actor, from: &str, to: &str, minute: u32) -> TimelineEntry {
        TimelineEntry::StatusChanged(StatusChange {
            id: ActivityId::from(format!("move-{minute}").as_str()),
            by,
            from: StatusKey::from(from),
            to: StatusKey::from(to),
            at: at(minute),
        })
    }

    /// A timeline whose plan revision is posted by a run's agent at minute 1 and edited at
    /// `edited`, followed by `changes`, with the revisions read from it.
    fn timeline(
        edited: u32,
        changes: Vec<TimelineEntry>,
    ) -> (Vec<TimelineEntry>, Vec<PlanRevision>) {
        timeline_by(agent(), edited, changes)
    }

    /// The same, the revision posted by `author`.
    fn timeline_by(
        author: Actor,
        edited: u32,
        changes: Vec<TimelineEntry>,
    ) -> (Vec<TimelineEntry>, Vec<PlanRevision>) {
        let content = plan_revision::render(
            &plan_revision::Draft {
                key: &IssueKey::from("APP-12"),
                number: 1,
                requirements: &Requirements::of(DESCRIPTION),
                sources: None,
                plan: "1. Add the form.",
                related: &[],
                approval: None,
            },
            None,
        );
        let mut entries = vec![
            moved(member("lee"), "backlog", "todo", 0),
            TimelineEntry::Comment(Comment {
                id: CommentId::from("revision-1"),
                author,
                parent: None,
                content,
                created_at: at(1),
                updated_at: at(edited),
                deleted: false,
                resolved: false,
                revision: None,
            }),
        ];
        entries.extend(changes);
        let revisions = plan_revision::revisions(&entries).unwrap();
        (entries, revisions)
    }

    fn issue(status: &str, description: &str) -> Issue {
        Issue {
            id: IssueId::from("issue-9"),
            key: IssueKey::from("APP-12"),
            number: steprail_multica::IssueNumber::from(12),
            title: "Sign-in".to_owned(),
            description: description.to_owned(),
            status: StatusKey::from(status),
            project: None,
            priority: steprail_multica::Priority::None,
            assignee: None,
            parent: None,
            stage: None,
            blockers: Vec::new(),
            dependents: None,
            last_activity_at: None,
            metadata: std::collections::BTreeMap::new(),
        }
    }

    fn catalog() -> StatusCatalog {
        [
            ("backlog", StatusCategory::Unstarted),
            ("todo", StatusCategory::Unstarted),
            ("in_progress", StatusCategory::Started),
            ("done", StatusCategory::Done),
        ]
        .into_iter()
        .map(|(key, category)| (StatusKey::from(key), category))
        .collect()
    }

    fn agent() -> Actor {
        Actor::Agent(AgentId::from("agent-1"))
    }

    fn parked() -> TimelineEntry {
        moved(agent(), "todo", "backlog", 2)
    }

    fn person() -> Writer {
        Writer::Member(UserId::from("kim"))
    }

    /// Judges a revision posted at minute 1, edited at `edited` and followed by `changes`, on an
    /// issue in `status` whose description is `DESCRIPTION`.
    fn judged(
        edited: u32,
        changes: Vec<TimelineEntry>,
        status: &str,
        writer: &Writer,
    ) -> Result<Approved, Unapproved> {
        judged_with(edited, changes, status, DESCRIPTION, writer)
    }

    fn judged_with(
        edited: u32,
        changes: Vec<TimelineEntry>,
        status: &str,
        description: &str,
        writer: &Writer,
    ) -> Result<Approved, Unapproved> {
        let (entries, revisions) = timeline(edited, changes);
        judge(
            &entries,
            &revisions,
            &issue(status, description),
            &catalog(),
            Some(writer),
            None,
        )
    }

    #[test]
    fn an_approval_lapses_when_the_requirement_sources_changed_or_were_never_recorded() {
        let (entries, mut revisions) = timeline_by(
            member("kim"),
            1,
            vec![parked(), moved(member("lee"), "backlog", "todo", 3)],
        );
        let now = Sources::of(b"criteria 2");
        let judged = |revisions: &[PlanRevision], sources: Option<&Sources>| {
            judge(
                &entries,
                revisions,
                &issue("todo", DESCRIPTION),
                &catalog(),
                Some(&person()),
                sources,
            )
        };
        assert_eq!(
            judged(&revisions, Some(&now)),
            Err(Unapproved::SourcesChanged { number: 1 })
        );
        revisions[0].sources = Some(Sources::of(b"criteria 1"));
        assert_eq!(
            judged(&revisions, Some(&now)),
            Err(Unapproved::SourcesChanged { number: 1 })
        );
        assert!(judged(&revisions, None).is_ok());
        revisions[0].sources = Some(now.clone());
        assert!(judged(&revisions, Some(&now)).is_ok());
    }

    /// The approval of revision 1 by `user`'s move at minute 3.
    fn approved_by(user: &str) -> Approved {
        Approved {
            number: 1,
            user: UserId::from(user),
            name: Some(format!("{user}'s name")),
            at: at(3),
            activity: ActivityId::from("move-3"),
        }
    }

    #[test]
    fn another_member_moving_the_plan_out_of_backlog_approves_it() {
        let approving = || vec![parked(), moved(member("lee"), "backlog", "todo", 3)];
        assert_eq!(
            judged(1, approving(), "todo", &person()),
            Ok(approved_by("lee"))
        );
        assert_eq!(
            judged(2, approving(), "todo", &person()),
            Ok(approved_by("lee")),
            "edited before the approval"
        );
        let by_the_owner = vec![parked(), moved(member("kim"), "backlog", "in_progress", 3)];
        assert_eq!(
            judged(
                1,
                by_the_owner,
                "in_progress",
                &Writer::Agent(AgentId::from("agent-1"))
            ),
            Ok(approved_by("kim")),
            "a run writes as its agent, so the daemon owner approves"
        );
    }

    #[test]
    fn the_member_who_posted_a_plan_does_not_approve_it_whoever_continues_the_work() {
        let judged_as = |mover: &str, writer: Option<&Writer>| {
            let (entries, revisions) = timeline_by(
                member("kim"),
                1,
                vec![parked(), moved(member(mover), "backlog", "todo", 3)],
            );
            judge(
                &entries,
                &revisions,
                &issue("todo", DESCRIPTION),
                &catalog(),
                writer,
                None,
            )
        };
        assert_eq!(
            judged_as("kim", Some(&Writer::Agent(AgentId::from("agent-1")))),
            Err(Unapproved::ByAuthor { number: 1 }),
            "a run continuing the local session that posted it"
        );
        assert_eq!(
            judged_as("kim", None),
            Err(Unapproved::ByAuthor { number: 1 }),
            "the work in flight, which knows no session"
        );
        assert_eq!(
            judged_as("kim", Some(&person())),
            Err(Unapproved::ByWriter { number: 1 }),
            "the local session that posted it"
        );
        assert_eq!(
            judged_as("lee", Some(&Writer::Agent(AgentId::from("agent-1")))),
            Ok(approved_by("lee"))
        );
    }

    #[test]
    fn no_other_move_and_no_changed_plan_or_description_counts() {
        let approving = || vec![parked(), moved(member("lee"), "backlog", "todo", 3)];
        let refused = [
            (
                judged(1, vec![parked()], "backlog", &person()),
                Unapproved::InBacklog { number: 1 },
            ),
            (
                judged(1, vec![], "todo", &person()),
                Unapproved::NotMovedOut {
                    number: 1,
                    status: StatusKey::from("todo"),
                },
            ),
            (
                judged(
                    1,
                    vec![parked(), moved(member("kim"), "backlog", "todo", 3)],
                    "todo",
                    &person(),
                ),
                Unapproved::ByWriter { number: 1 },
            ),
            (
                judged(
                    1,
                    vec![parked(), moved(agent(), "backlog", "todo", 3)],
                    "todo",
                    &Writer::Agent(AgentId::from("agent-1")),
                ),
                Unapproved::NotByMember {
                    number: 1,
                    by: agent(),
                },
            ),
            (
                judged(
                    1,
                    vec![parked(), moved(Actor::System, "backlog", "todo", 3)],
                    "todo",
                    &Writer::Agent(AgentId::from("agent-1")),
                ),
                Unapproved::NotByMember {
                    number: 1,
                    by: Actor::System,
                },
            ),
            (
                judged(
                    1,
                    vec![
                        parked(),
                        moved(member("lee"), "backlog", "todo", 3),
                        moved(member("lee"), "todo", "backlog", 4),
                        moved(member("lee"), "backlog", "done", 5),
                    ],
                    "done",
                    &person(),
                ),
                Unapproved::NotForWork {
                    number: 1,
                    to: StatusKey::from("done"),
                },
            ),
            (
                judged(3, approving(), "todo", &person()),
                Unapproved::Edited {
                    number: 1,
                    by: "lee's name".to_owned(),
                },
            ),
            (
                judged_with(
                    1,
                    approving(),
                    "todo",
                    "Sign in with Google and GitHub.",
                    &person(),
                ),
                Unapproved::RequirementsChanged { number: 1 },
            ),
        ];
        for (judged, expected) in refused {
            assert_eq!(judged, Err(expected));
        }
        assert_eq!(
            judge(
                &[],
                &[],
                &issue("todo", DESCRIPTION),
                &catalog(),
                Some(&person()),
                None,
            ),
            Err(Unapproved::NoRevision)
        );
    }
}
