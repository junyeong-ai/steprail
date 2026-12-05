//! Plan revisions: each version of the plan an issue's work follows, as the comment `post_plan`
//! writes on the issue, and how the step tools read them back from the issue's timeline. The
//! comment carries the plan under its heading and above a `steprail` code block that marks the
//! revision. Multica's web editor keeps a code block when a person edits the comment, where it drops
//! HTML comments, so an edited revision is still found, and its approval lapses rather than passing
//! to the revision before it.

use std::fmt::Write as _;

use schemars::JsonSchema;
use serde::Deserialize;
use steprail_contract::Approver;
use steprail_multica::{COMMENT_MAX_CHARS, Comment, CommentId, IssueId, IssueKey, TimelineEntry};

use crate::issue_comment::{self, Ask};
use crate::{marker, sha256};

/// The version of the marker's form this Steprail writes and reads.
const VERSION: u32 = 0;
/// The kind of the marker that follows a plan. Its block ends the plan, so a plan holding the
/// block's opening line could end itself early.
pub(crate) const KIND: &str = "plan-revision";
/// The kind of the marker that ends the comment telling another issue what a plan revision says of
/// it, by which a later call finds that it was told.
const RELATION_KIND: &str = "relation";

/// The digest of an issue's description when a plan revision was posted: the requirements the plan
/// answers. An approval lapses when the description no longer matches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Requirements(String);

impl Requirements {
    pub(crate) fn of(description: &str) -> Self {
        Self(sha256::hex(description.as_bytes()))
    }
}

/// The digest of what the repository's requirements command printed for a plan revision: the
/// requirement sources the plan answers beside the issue's description. An approval lapses when the
/// sources no longer match it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sources(String);

impl Sources {
    pub(crate) fn of(printed: &[u8]) -> Self {
        Self(sha256::hex(printed))
    }
}

/// Whether `text` is a SHA-256 digest as a marker writes one: 64 lowercase hexadecimal digits.
fn is_digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// How a plan relates to another issue's work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Relation {
    /// This work can go on only after that issue is finished.
    DependsOn,
    /// The two plans or their changes may not fit together.
    ConflictsWith,
    /// This work may be the same as that issue's, which came first. People decide whether it is.
    Duplicates,
}

impl Relation {
    /// How a plan revision's marker names it.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::DependsOn => "depends_on",
            Self::ConflictsWith => "conflicts_with",
            Self::Duplicates => "duplicates",
        }
    }

    /// How a plan revision names it to people.
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::DependsOn => "기대는 이슈",
            Self::ConflictsWith => "충돌할 수 있는 이슈",
            Self::Duplicates => "중복일 수 있는 이슈",
        }
    }

    fn from_name(name: &str) -> Option<Self> {
        [Self::DependsOn, Self::ConflictsWith, Self::Duplicates]
            .into_iter()
            .find(|relation| relation.name() == name)
    }
}

/// Another issue a plan names, with why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Related {
    pub(crate) issue: IssueId,
    pub(crate) key: IssueKey,
    pub(crate) relation: Relation,
    /// Why, on one line.
    pub(crate) note: String,
}

impl Related {
    fn is(&self, named: &NamedRelation) -> bool {
        self.key == named.key && self.relation == named.relation
    }
}

/// A relation as a plan revision's marker records it: the other issue by its key alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NamedRelation {
    pub(crate) key: IssueKey,
    pub(crate) relation: Relation,
}

/// A plan revision about to be posted.
pub(crate) struct Draft<'a> {
    /// The key of the issue it is posted on.
    pub(crate) key: &'a IssueKey,
    pub(crate) number: u32,
    pub(crate) requirements: &'a Requirements,
    /// The requirement sources it answers, when the repository contract declares them.
    pub(crate) sources: Option<&'a Sources>,
    pub(crate) plan: &'a str,
    pub(crate) related: &'a [Related],
    /// The approval it needs, when the repository contract wants plan revisions approved.
    pub(crate) approval: Option<NeededApproval<'a>>,
}

/// Who must approve a plan revision, and the note that tells people how.
pub(crate) struct NeededApproval<'a> {
    pub(crate) approver: Approver,
    pub(crate) note: &'a str,
}

/// A plan revision read from its comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlanRevision {
    /// Its number on the issue, from 1.
    pub(crate) number: u32,
    /// The requirements it answers.
    pub(crate) requirements: Requirements,
    /// The requirement sources it answers, when the repository contract declared them.
    pub(crate) sources: Option<Sources>,
    /// The other issues it names, as its marker records them.
    pub(crate) related: Vec<NamedRelation>,
    /// Who must approve it, as its marker records; `None` when the repository contract wanted no
    /// approval when it was posted.
    pub(crate) approver: Option<Approver>,
    /// The plan, in Markdown.
    pub(crate) plan: String,
    /// The comment that holds it.
    pub(crate) comment: Comment,
}

/// Why a plan cannot be posted, or the issue's plan revisions cannot be read.
#[derive(Debug, thiserror::Error)]
pub(crate) enum PlanError {
    #[error("the plan is blank")]
    Blank,
    #[error(
        "a related issue's note is blank; say what this plan needs from that issue, or where the two meet"
    )]
    BlankNote,
    #[error(
        "the plan holds `{}`, which opens the code block the step tools mark a plan revision with",
        marker::OPENING
    )]
    Reserved,
    #[error(
        "comment {comment} marks a plan revision but {reason}; post_plan writes a revision whole, so the comment was changed by hand. Delete or restore it, then post the plan again"
    )]
    Malformed { comment: CommentId, reason: String },
    #[error(
        "comment {comment} holds a plan revision of version {version}, which a newer Steprail wrote; this one reads version {VERSION}. Install the Steprail that reads it"
    )]
    Newer { comment: CommentId, version: u32 },
}

/// A note on a related issue as it is posted: on one line, so it never starts a line a marker
/// could be read from, and refused when it is blank.
pub(crate) fn note_text(note: &str) -> Result<String, PlanError> {
    let note = note.split_whitespace().collect::<Vec<_>>().join(" ");
    if note.is_empty() {
        Err(PlanError::BlankNote)
    } else {
        Ok(note)
    }
}

/// The relations of `related` that `previous` does not name, which are what a new revision
/// records in Multica.
pub(crate) fn new_relations<'a>(
    related: &'a [Related],
    previous: Option<&'a PlanRevision>,
) -> impl Iterator<Item = &'a Related> {
    let named = previous.map_or(&[][..], |previous| &previous.related);
    related
        .iter()
        .filter(move |related| !named.iter().any(|named| related.is(named)))
}

/// The relations `previous` names that `related` no longer does.
pub(crate) fn dropped_relations<'a>(
    related: &'a [Related],
    previous: &'a PlanRevision,
) -> impl Iterator<Item = &'a NamedRelation> {
    previous
        .related
        .iter()
        .filter(move |named| !related.iter().any(|related| related.is(named)))
}

impl PlanRevision {
    /// Whether posting `plan` with `related` for `requirements` and `sources` would only repeat
    /// this revision. A revision for a description or sources that changed since this one is not a
    /// repeat, since an approval of this one has lapsed. The notes are not compared, since the
    /// marker does not keep them.
    pub(crate) fn repeated_by(
        &self,
        requirements: &Requirements,
        sources: Option<&Sources>,
        plan: &str,
        related: &[Related],
    ) -> bool {
        self.requirements == *requirements
            && self.sources.as_ref() == sources
            && self.plan == plan
            && new_relations(related, Some(self)).next().is_none()
            && dropped_relations(related, self).next().is_none()
    }
}

/// The plan as it is posted: trimmed, and refused when it is blank or holds a marker.
pub(crate) fn plan_text(plan: &str) -> Result<&str, PlanError> {
    let plan = plan.trim();
    if plan.is_empty() {
        Err(PlanError::Blank)
    } else if plan.contains(marker::OPENING) {
        Err(PlanError::Reserved)
    } else {
        Ok(plan)
    }
}

/// The issue's plan revisions, in the timeline's order. A deleted comment's revision was
/// withdrawn and is left out; a comment that marks a revision but cannot be read is refused rather
/// than left out, since leaving it out would make an older revision the latest.
pub(crate) fn revisions(timeline: &[TimelineEntry]) -> Result<Vec<PlanRevision>, PlanError> {
    timeline
        .iter()
        .filter_map(|entry| match entry {
            TimelineEntry::Comment(comment) if !comment.deleted => read(comment),
            _ => None,
        })
        .collect()
}

/// The marker that ends the comment telling another issue that plan revision `number` of `issue`
/// names `relation` to it.
pub(crate) fn relation_marker(issue: &IssueId, number: u32, relation: Relation) -> String {
    marker::block(
        RELATION_KIND,
        &format!(
            "version={VERSION} issue={issue} revision={number} relation={}",
            relation.name()
        ),
    )
}

/// Whether `timeline`, another issue's, holds a comment telling it that plan revision `number` of
/// `issue` names `relation` to it, leaving out deleted comments.
pub(crate) fn told(
    timeline: &[TimelineEntry],
    issue: &IssueId,
    number: u32,
    relation: Relation,
) -> bool {
    let (issue, number) = (issue.to_string(), number.to_string());
    timeline
        .iter()
        .filter_map(|entry| match entry {
            TimelineEntry::Comment(comment) if !comment.deleted => {
                marker::last(&comment.content, RELATION_KIND)
            }
            _ => None,
        })
        .any(|found| {
            let field = |key| marker::field(found.fields, key);
            field("issue") == Some(issue.as_str())
                && field("revision") == Some(number.as_str())
                && field("relation") == Some(relation.name())
        })
}

/// The number the next plan revision takes.
pub(crate) fn next_number(revisions: &[PlanRevision]) -> u32 {
    revisions
        .iter()
        .map(|revision| revision.number)
        .max()
        .unwrap_or(0)
        + 1
}

/// The heading above a revision's plan: what a reader of the comment finds first below its opening,
/// and where the plan starts.
fn heading(number: u32) -> String {
    format!("### 플랜 리비전 {number}")
}

/// The comment holding `draft`: its plan and marker block, the issues it relates to, what changed
/// from `previous`, how to close the issue when it duplicates another, and how it is approved when
/// it needs approval.
pub(crate) fn render(draft: &Draft<'_>, previous: Option<&PlanRevision>) -> String {
    let Draft {
        key,
        number,
        requirements,
        sources,
        plan,
        related,
        approval,
    } = draft;
    let mut marker = format!(
        "version={VERSION} number={number} requirements={}",
        requirements.0
    );
    if let Some(sources) = sources {
        let _ = write!(marker, " sources={}", sources.0);
    }
    if !related.is_empty() {
        let pairs: Vec<String> = related
            .iter()
            .map(|related| format!("{}:{}", related.key, related.relation.name()))
            .collect();
        let _ = write!(marker, " related={}", pairs.join(","));
    }
    if let Some(approval) = approval {
        let _ = write!(marker, " approver={}", approver_name(approval.approver));
    }
    let originals: Vec<&IssueKey> = related
        .iter()
        .filter(|related| related.relation == Relation::Duplicates)
        .map(|related| &related.key)
        .collect();
    let mut headline = format!("플랜을 올렸습니다(리비전 {number}).");
    if approval.is_some() {
        headline.push_str(" 승인이 필요합니다.");
    }
    if !originals.is_empty() {
        headline.push_str(" 다른 이슈와 같은 일일 수 있습니다.");
    }
    let asks = [
        Ask {
            label: "중복",
            items: originals
                .iter()
                .map(|original| {
                    format!(
                        "이 이슈의 일은 {original}의 일과 같을 수 있습니다. 같은 일이면 이슈 메뉴의 '중복으로 표시'를 쓰거나 다음 명령으로 이 이슈를 닫습니다: `multica issue status {key} cancelled --duplicate-of {original}`"
                    )
                })
                .collect(),
        },
        Ask {
            label: "승인",
            items: approval
                .iter()
                .map(|approval| approval.note.to_owned())
                .collect(),
        },
    ];
    let mut text = format!(
        "{}{}\n\n{plan}\n\n{}",
        issue_comment::opening(&headline, &asks),
        heading(*number),
        marker::block(KIND, &marker)
    );
    if !related.is_empty() {
        text.push_str("\n#### 관련 작업\n\n");
        for related in *related {
            let _ = writeln!(
                text,
                "- {} [{}](mention://issue/{}): {}",
                related.relation.label(),
                related.key,
                related.issue,
                related.note
            );
        }
    }
    if let Some(previous) = previous {
        let shown = changes(draft, previous, Diff::Shown);
        if text.chars().count() + shown.chars().count() > COMMENT_MAX_CHARS {
            text.push_str(&changes(draft, previous, Diff::Left));
        } else {
            text.push_str(&shown);
        }
    }
    text
}

/// Whether a revision's comment shows how its plan differs from the revision before.
#[derive(Clone, Copy)]
enum Diff {
    Shown,
    /// Left out, since with it the comment is longer than Multica takes.
    Left,
}

/// How the marker names `approver`.
const fn approver_name(approver: Approver) -> &'static str {
    match approver {
        Approver::AnotherMember => "another_member",
    }
}

/// The approver the marker names `name`.
fn approver_named(name: &str) -> Option<Approver> {
    match name {
        "another_member" => Some(Approver::AnotherMember),
        _ => None,
    }
}

/// What changed from `previous`: the plan's lines as a diff, or that they changed when the diff is
/// left out, and the relations added and dropped.
fn changes(draft: &Draft<'_>, previous: &PlanRevision, shown: Diff) -> String {
    let Draft {
        requirements,
        sources,
        plan,
        related,
        ..
    } = draft;
    let (requirements, sources, plan, related) = (*requirements, *sources, *plan, *related);
    let mut changes = String::new();
    let text = &mut changes;
    let _ = writeln!(text, "\n#### 리비전 {}에서 바뀐 것", previous.number);
    if previous.plan != plan
        && let Diff::Left = shown
    {
        let _ = writeln!(
            text,
            "\n플랜이 바뀌었습니다. 차이를 함께 실으면 댓글이 Multica가 받는 길이를 넘어 싣지 않았습니다."
        );
    } else if previous.plan != plan {
        let diff =
            similar::TextDiff::from_lines(format!("{}\n", previous.plan), format!("{plan}\n"))
                .unified_diff()
                .context_radius(3)
                .to_string();
        let fence = fence(&diff);
        let _ = write!(text, "\n{fence}diff\n{diff}{fence}\n");
    }
    let added: Vec<String> = new_relations(related, Some(previous))
        .map(|related| format!("{} {}", related.relation.label(), related.key))
        .collect();
    let dropped: Vec<String> = dropped_relations(related, previous)
        .map(|named| format!("{} {}", named.relation.label(), named.key))
        .collect();
    let described = previous.requirements != *requirements;
    let other_sources = sources.is_some() && previous.sources.as_ref() != sources;
    if described || other_sources || !added.is_empty() || !dropped.is_empty() {
        text.push('\n');
    }
    if described {
        let _ = writeln!(
            text,
            "- 이슈 설명이 바뀌었습니다. 이 리비전은 지금의 설명에 답합니다."
        );
    }
    if other_sources {
        let _ = writeln!(
            text,
            "- 저장소의 요구사항 출처가 바뀌었습니다. 이 리비전은 지금의 출처에 답합니다."
        );
    }
    if !added.is_empty() {
        let _ = writeln!(text, "- 관련 작업에 더한 것: {}", added.join(", "));
    }
    if !dropped.is_empty() {
        let _ = writeln!(text, "- 관련 작업에서 뺀 것: {}", dropped.join(", "));
    }
    changes
}

/// A code fence longer than any run of backticks in `text`, so nothing inside closes it.
fn fence(text: &str) -> String {
    let longest = text
        .split(|character| character != '`')
        .map(str::len)
        .max()
        .unwrap_or(0);
    "`".repeat(longest.max(2) + 1)
}

/// The plan revision `comment` holds, or `None` when it holds none. Its plan is what stands between
/// the heading `render` puts above it and the marker block, or all that stands above the marker
/// block when the heading is gone.
fn read(comment: &Comment) -> Option<Result<PlanRevision, PlanError>> {
    let lines: Vec<&str> = comment.content.lines().collect();
    let mut blocks = marker::find(&lines, KIND).into_iter();
    let marker::Found {
        opening,
        fields,
        closed,
    } = blocks.next()?;
    let malformed = |reason: &str| PlanError::Malformed {
        comment: comment.id.clone(),
        reason: reason.to_owned(),
    };
    if blocks.next().is_some() {
        return Some(Err(malformed("it holds more than one marker block")));
    }
    if !closed {
        return Some(Err(malformed("its marker block is not closed")));
    }
    Some(fields_of(fields, comment).map(
        |Fields {
             number,
             requirements,
             sources,
             related,
             approver,
         }| {
            let above = &lines[..opening];
            let heading = heading(number);
            let plan = above
                .iter()
                .position(|line| *line == heading)
                .map_or(above, |at| &above[at + 1..]);
            PlanRevision {
                number,
                requirements,
                sources,
                related,
                approver,
                plan: plan.join("\n").trim().to_owned(),
                comment: comment.clone(),
            }
        },
    ))
}

/// What a marker names, judged by its version first, so a newer marker is reported as newer. A
/// relation this Steprail does not know is left out, so a later one may add kinds. An approver it
/// does not know is refused instead, since leaving it out would read as needing no approval.
fn fields_of(fields: &str, comment: &Comment) -> Result<Fields, PlanError> {
    let malformed = |reason: String| PlanError::Malformed {
        comment: comment.id.clone(),
        reason,
    };
    let field = |key: &str| marker::field(fields, key);
    let value =
        |key: &str| field(key).ok_or_else(|| malformed(format!("its marker has no `{key}`")));
    let version: u32 = value("version")?
        .parse()
        .map_err(|_| malformed("its `version` is not a number".to_owned()))?;
    if version != VERSION {
        return Err(PlanError::Newer {
            comment: comment.id.clone(),
            version,
        });
    }
    let number: u32 = value("number")?
        .parse()
        .ok()
        .filter(|number| *number > 0)
        .ok_or_else(|| malformed("its `number` is not a positive number".to_owned()))?;
    let requirements = value("requirements")?;
    if !is_digest(requirements) {
        return Err(malformed(
            "its `requirements` is not a SHA-256 digest".to_owned(),
        ));
    }
    let sources = field("sources")
        .map(|sources| {
            if is_digest(sources) {
                Ok(Sources(sources.to_owned()))
            } else {
                Err(malformed(
                    "its `sources` is not a SHA-256 digest".to_owned(),
                ))
            }
        })
        .transpose()?;
    let mut related = Vec::new();
    for pair in field("related")
        .into_iter()
        .flat_map(|pairs| pairs.split(','))
    {
        let Some((key, relation)) = pair.split_once(':').filter(|(key, _)| !key.is_empty()) else {
            return Err(malformed(format!(
                "its `related` holds {pair:?}, not `<key>:<relation>`"
            )));
        };
        if let Some(relation) = Relation::from_name(relation) {
            related.push(NamedRelation {
                key: IssueKey::from(key),
                relation,
            });
        }
    }
    let approver = field("approver")
        .map(|name| {
            approver_named(name).ok_or_else(|| {
                malformed(format!(
                    "its `approver` is {name:?}, which this Steprail does not know"
                ))
            })
        })
        .transpose()?;
    Ok(Fields {
        number,
        requirements: Requirements(requirements.to_owned()),
        sources,
        related,
        approver,
    })
}

/// What a marker names.
struct Fields {
    number: u32,
    requirements: Requirements,
    sources: Option<Sources>,
    related: Vec<NamedRelation>,
    approver: Option<Approver>,
}

#[cfg(test)]
mod tests {
    use std::sync::LazyLock;

    use steprail_multica::Actor;

    use super::*;

    fn comment(id: &str, content: &str, deleted: bool) -> TimelineEntry {
        let at = jiff::Timestamp::UNIX_EPOCH;
        TimelineEntry::Comment(Comment {
            id: CommentId::from(id),
            author: Actor::System,
            parent: None,
            content: content.to_owned(),
            created_at: at,
            updated_at: at,
            deleted,
            resolved: false,
            revision: None,
        })
    }

    const PLAN: &str = "1. Add the sign-in route.\n2. Test it:\n\n```sh\ncargo test\n```";

    static KEY: LazyLock<IssueKey> = LazyLock::new(|| IssueKey::from("APP-12"));

    fn draft<'a>(
        number: u32,
        requirements: &'a Requirements,
        plan: &'a str,
        related: &'a [Related],
        approval: Option<NeededApproval<'a>>,
    ) -> Draft<'a> {
        Draft {
            key: &KEY,
            number,
            requirements,
            sources: None,
            plan,
            related,
            approval,
        }
    }

    #[test]
    fn a_revision_leaves_out_the_diff_that_would_make_it_longer_than_multica_takes() {
        let requirements = Requirements::of("Sign in with Google.");
        let lines = |word: &str| {
            (0..1_500).fold(String::new(), |mut text, line| {
                let _ = writeln!(text, "- {word} {line} of the sign-in route");
                text
            })
        };
        let before = lines("step");
        let first = render(&draft(1, &requirements, &before, &[], None), None);
        let posted = revisions(&[comment("c1", &first, false)])
            .unwrap()
            .remove(0);
        let after = lines("stage");
        let small = render(
            &draft(2, &requirements, "1. Add the route.", &[], None),
            Some(&posted),
        );
        assert!(small.contains("```diff\n"), "a diff that fits is shown");

        let large = render(&draft(2, &requirements, &after, &[], None), Some(&posted));
        assert!(large.chars().count() <= COMMENT_MAX_CHARS);
        assert!(!large.contains("```diff"));
        assert!(
            large.contains("차이를 함께 실으면 댓글이 Multica가 받는 길이를 넘어 싣지 않았습니다.")
        );
        let read =
            revisions(&[comment("c1", &first, false), comment("c2", &large, false)]).unwrap();
        assert_eq!(read[1].plan, after.trim_end());
    }

    #[test]
    fn a_revision_records_the_requirement_sources_and_a_change_of_them_is_not_a_repeat() {
        let requirements = Requirements::of("Sign in with Google.");
        let (before, now) = (Sources::of(b"criteria 1"), Sources::of(b"criteria 2"));
        let first = Draft {
            sources: Some(&before),
            ..draft(1, &requirements, PLAN, &[], None)
        };
        let posted = revisions(&[comment("c1", &render(&first, None), false)])
            .unwrap()
            .remove(0);
        assert_eq!(posted.sources.as_ref(), Some(&before));
        assert!(posted.repeated_by(&requirements, Some(&before), PLAN, &[]));
        assert!(!posted.repeated_by(&requirements, Some(&now), PLAN, &[]));
        let second = Draft {
            sources: Some(&now),
            ..draft(2, &requirements, PLAN, &[], None)
        };
        assert!(render(&second, Some(&posted)).contains(
            "\n- 저장소의 요구사항 출처가 바뀌었습니다. 이 리비전은 지금의 출처에 답합니다.\n"
        ));
        let unrecorded = revisions(&[comment(
            "c2",
            &render(&draft(1, &requirements, PLAN, &[], None), None),
            false,
        )])
        .unwrap()
        .remove(0);
        assert_eq!(unrecorded.sources, None);
    }

    fn named(key: &str, relation: Relation) -> NamedRelation {
        NamedRelation {
            key: IssueKey::from(key),
            relation,
        }
    }

    fn related(key: &str, relation: Relation) -> Related {
        Related {
            issue: IssueId::from(format!("id-of-{key}").as_str()),
            key: IssueKey::from(key),
            relation,
            note: format!("{key} and this plan meet in the form"),
        }
    }

    #[test]
    fn a_revision_posted_with_its_heading_first_still_reads_as_posted() {
        let posted = format!(
            "### 플랜 리비전 1\n\n1. Add the form.\n\n```steprail\nplan-revision version=0 number=1 requirements={}\n```\n",
            Requirements::of("").0
        );
        let read = revisions(&[comment("c1", &posted, false)]).unwrap();
        assert_eq!(
            read.iter()
                .map(|revision| (revision.number, revision.plan.as_str()))
                .collect::<Vec<_>>(),
            [(1, "1. Add the form.")]
        );
    }

    #[test]
    fn a_rendered_revision_reads_back_with_what_changed_from_the_one_before() {
        let requirements = Requirements::of("Sign in with Google.");
        let depends = [related("APP-7", Relation::DependsOn)];
        let first = render(&draft(1, &requirements, PLAN, &depends, None), None);
        assert!(
            first.contains("\n#### 관련 작업\n\n- 기대는 이슈 [APP-7](mention://issue/id-of-APP-7): APP-7 and this plan meet in the form\n"),
            "{first}"
        );
        let [first] =
            <[_; 1]>::try_from(revisions(&[comment("c1", &first, false)]).unwrap()).unwrap();
        assert_eq!((first.number, first.plan.as_str()), (1, PLAN));
        assert_eq!(first.requirements, requirements);
        assert_eq!(first.related, [named("APP-7", Relation::DependsOn)]);
        let both = [
            related("APP-7", Relation::DependsOn),
            related("APP-9", Relation::ConflictsWith),
        ];
        let new: Vec<&str> = new_relations(&both, Some(&first))
            .map(|related| related.key.as_ref())
            .collect();
        assert_eq!(new, ["APP-9"]);

        let changed = PLAN.replace("cargo test", "cargo nextest run");
        let second = render(
            &draft(
                2,
                &requirements,
                &changed,
                &[],
                Some(NeededApproval {
                    approver: Approver::AnotherMember,
                    note: "Lee가 이슈를 옮기면 승인됩니다.",
                }),
            ),
            Some(&first),
        );
        assert!(
            second.starts_with(
                "플랜을 올렸습니다(리비전 2). 승인이 필요합니다.\n\n> **승인:** Lee가 이슈를 옮기면 승인됩니다.\n\n### 플랜 리비전 2\n"
            ),
            "{second}"
        );
        assert!(
            second.contains("#### 리비전 1에서 바뀐 것\n\n````diff\n"),
            "{second}"
        );
        assert!(
            second.contains("-cargo test\n+cargo nextest run\n"),
            "{second}"
        );
        assert!(
            second.contains("\n- 관련 작업에서 뺀 것: 기대는 이슈 APP-7\n"),
            "{second}"
        );
        let related_only = render(&draft(2, &requirements, PLAN, &both, None), Some(&first));
        assert!(
            related_only.ends_with(
                "#### 리비전 1에서 바뀐 것\n\n- 관련 작업에 더한 것: 충돌할 수 있는 이슈 APP-9\n"
            ),
            "{related_only}"
        );
        let read = revisions(&[
            comment(
                "c1",
                &render(&draft(1, &requirements, PLAN, &[], None), None),
                false,
            ),
            comment("c2", "Looks good", false),
            comment("c3", &second, false),
        ])
        .unwrap();
        let numbers: Vec<(u32, &str)> = read
            .iter()
            .map(|revision| (revision.number, revision.plan.as_str()))
            .collect();
        assert_eq!(numbers, [(1, PLAN), (2, changed.as_str())]);
        let approvers: Vec<Option<Approver>> =
            read.iter().map(|revision| revision.approver).collect();
        assert_eq!(approvers, [None, Some(Approver::AnotherMember)]);
        assert_eq!(next_number(&read), 3);
    }

    #[test]
    fn a_revision_naming_a_duplicate_says_how_to_close_the_issue_before_how_to_approve_it() {
        let requirements = Requirements::of("");
        let duplicates = [related("API-2", Relation::Duplicates)];
        let posted = render(
            &draft(
                1,
                &requirements,
                PLAN,
                &duplicates,
                Some(NeededApproval {
                    approver: Approver::AnotherMember,
                    note: "Lee가 이슈를 옮기면 승인됩니다.",
                }),
            ),
            None,
        );
        assert!(
            posted.starts_with(
                "플랜을 올렸습니다(리비전 1). 승인이 필요합니다. 다른 이슈와 같은 일일 수 있습니다.\n\n> **중복:** 이 이슈의 일은 API-2의 일과 같을 수 있습니다. 같은 일이면 이슈 메뉴의 '중복으로 표시'를 쓰거나 다음 명령으로 이 이슈를 닫습니다: `multica issue status APP-12 cancelled --duplicate-of API-2`\n\n> **승인:** Lee가 이슈를 옮기면 승인됩니다.\n\n### 플랜 리비전 1\n"
            ),
            "{posted}"
        );
        assert!(
            posted.contains("\n- 중복일 수 있는 이슈 [API-2](mention://issue/id-of-API-2): "),
            "{posted}"
        );
        let read = revisions(&[comment("c1", &posted, false)]).unwrap();
        assert_eq!(read[0].related, [named("API-2", Relation::Duplicates)]);
        assert_eq!(read[0].plan, PLAN);
    }

    #[test]
    fn a_deleted_revision_is_withdrawn_and_a_broken_one_is_refused() {
        let requirements = Requirements::of("");
        let posted = render(&draft(1, &requirements, PLAN, &[], None), None);
        let digest = &requirements.0;
        let later_kind = posted.replace(
            digest,
            &format!("{digest} related=APP-7:depends_on,APP-8:replaces"),
        );
        assert_eq!(
            revisions(&[comment("c1", &later_kind, false)]).unwrap()[0].related,
            [named("APP-7", Relation::DependsOn)],
            "a relation a later Steprail adds is left out"
        );
        assert_eq!(revisions(&[comment("c1", &posted, true)]).unwrap(), []);
        let unknown_approver = posted.replace(digest, &format!("{digest} approver=the_owner"));
        assert!(
            matches!(
                revisions(&[comment("c1", &unknown_approver, false)]),
                Err(PlanError::Malformed { reason, .. }) if reason.contains("`approver`")
            ),
            "an approver a later Steprail adds is refused, not read as needing no approval"
        );

        for (broken, reason) in [
            (
                posted.replace(&format!("{digest}\n```\n"), digest),
                "its marker block is not closed",
            ),
            (
                format!("{posted}{posted}"),
                "it holds more than one marker block",
            ),
            (
                posted.replace("requirements=", "requirements=x"),
                "is not a SHA-256 digest",
            ),
            (
                posted.replace("number=1", "number=0"),
                "is not a positive number",
            ),
        ] {
            let error = revisions(&[comment("c1", &broken, false)]).unwrap_err();
            assert!(
                matches!(&error, PlanError::Malformed { .. }) && error.to_string().contains(reason),
                "{reason}: {error}"
            );
        }
        let newer = posted.replace("version=0", "version=1");
        assert!(matches!(
            revisions(&[comment("c1", &newer, false)]),
            Err(PlanError::Newer { version: 1, .. })
        ));
    }

    #[test]
    fn a_revision_a_person_edited_in_the_web_editor_is_still_read() {
        let requirements = Requirements::of("");
        let posted = render(&draft(3, &requirements, PLAN, &[], None), None);
        let edited = posted
            .replace("### 플랜 리비전 3\n\n", "### 플랜 리비전 3\n\n\n\n")
            .replace("sign-in route.", "sign-in route, then the sign-out route.");
        let [revision] =
            <[_; 1]>::try_from(revisions(&[comment("c1", &edited, false)]).unwrap()).unwrap();
        assert_eq!(revision.number, 3);
        assert!(
            revision
                .plan
                .starts_with("1. Add the sign-in route, then the sign-out route.\n"),
            "{}",
            revision.plan
        );
    }

    #[test]
    fn a_note_is_folded_onto_one_line_and_refused_when_blank() {
        assert_eq!(
            note_text(" needs\n the  token ").unwrap(),
            "needs the token"
        );
        assert!(matches!(note_text("\n"), Err(PlanError::BlankNote)));
    }

    #[test]
    fn a_plan_is_refused_when_blank_or_holding_a_marker() {
        assert!(matches!(plan_text(" \n "), Err(PlanError::Blank)));
        assert!(matches!(
            plan_text(&format!("step\n{}\nmore", marker::OPENING)),
            Err(PlanError::Reserved)
        ));
        assert_eq!(plan_text("\n step \n").unwrap(), "step");
    }
}
