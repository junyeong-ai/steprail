//! Plan revisions: each version of the plan an issue's work follows, as the comment `post_plan`
//! writes on the issue, and how the step tools read them back from the issue's timeline. The
//! comment carries the plan between two HTML comments, which Multica keeps and does not show, so a
//! step tools of another Steprail commit finds it again.

use std::fmt::Write as _;

use sha2::{Digest as _, Sha256};
use steprail_multica::{Comment, CommentId, TimelineEntry};

/// The version of the markers' form this Steprail writes and reads.
const VERSION: u32 = 0;
/// How the line before a plan starts.
const START: &str = "<!-- steprail:plan-revision ";
/// The line after a plan.
const END: &str = "<!-- steprail:plan-end -->";
/// How every marker the step tools write starts. A plan holding it could end itself early.
const RESERVED: &str = "<!-- steprail:";

/// The digest of an issue's description when a plan revision was posted: the requirements the plan
/// answers. An approval lapses when the description no longer matches it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Requirements(String);

impl Requirements {
    pub(crate) fn of(description: &str) -> Self {
        let digest = Sha256::digest(description.as_bytes());
        let mut hex = String::with_capacity(64);
        for byte in digest {
            let _ = write!(hex, "{byte:02x}");
        }
        Self(hex)
    }
}

/// A plan revision read from its comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlanRevision {
    /// Its number on the issue, from 1.
    pub(crate) number: u32,
    /// The requirements it answers.
    pub(crate) requirements: Requirements,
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
        "the plan holds `{RESERVED}`, which the step tools use to mark where a plan revision starts and ends"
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

/// The plan as it is posted: trimmed, and refused when it is blank or holds a marker.
pub(crate) fn plan_text(plan: &str) -> Result<&str, PlanError> {
    let plan = plan.trim();
    if plan.is_empty() {
        Err(PlanError::Blank)
    } else if plan.contains(RESERVED) {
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

/// The number the next plan revision takes.
pub(crate) fn next_number(revisions: &[PlanRevision]) -> u32 {
    revisions
        .iter()
        .map(|revision| revision.number)
        .max()
        .unwrap_or(0)
        + 1
}

/// The comment holding plan revision `number` of `plan`, with what changed from `previous` and,
/// when the plan needs approval, `note` saying how it is approved.
pub(crate) fn render(
    number: u32,
    requirements: &Requirements,
    plan: &str,
    previous: Option<&PlanRevision>,
    note: Option<&str>,
) -> String {
    let mut text = format!(
        "### 플랜 리비전 {number}\n\n{START}version={VERSION} number={number} requirements={} -->\n\n{plan}\n\n{END}\n",
        requirements.0
    );
    if let Some(previous) = previous {
        let diff =
            similar::TextDiff::from_lines(format!("{}\n", previous.plan), format!("{plan}\n"))
                .unified_diff()
                .context_radius(3)
                .to_string();
        let fence = fence(&diff);
        let _ = write!(
            text,
            "\n#### 리비전 {}에서 바뀐 것\n\n{fence}diff\n{diff}{fence}\n",
            previous.number
        );
    }
    if let Some(note) = note {
        let _ = write!(text, "\n{note}\n");
    }
    text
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

/// The plan revision `comment` holds, or `None` when it holds none.
fn read(comment: &Comment) -> Option<Result<PlanRevision, PlanError>> {
    let lines: Vec<&str> = comment.content.lines().collect();
    let mut starts = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.starts_with(START));
    let (start, marker) = starts.next()?;
    let malformed = |reason: &str| PlanError::Malformed {
        comment: comment.id.clone(),
        reason: reason.to_owned(),
    };
    if starts.next().is_some() {
        return Some(Err(malformed("it holds more than one start marker")));
    }
    let Some(fields) = marker
        .strip_prefix(START)
        .and_then(|rest| rest.strip_suffix(" -->"))
    else {
        return Some(Err(malformed("its start marker is not closed")));
    };
    Some(
        fields_of(fields, comment).and_then(|(number, requirements)| {
            let end = lines
                .iter()
                .skip(start + 1)
                .position(|line| *line == END)
                .ok_or_else(|| malformed("it has no end marker"))?;
            let plan = lines[start + 1..start + 1 + end]
                .join("\n")
                .trim()
                .to_owned();
            Ok(PlanRevision {
                number,
                requirements,
                plan,
                comment: comment.clone(),
            })
        }),
    )
}

/// The number and requirements a start marker names, judged by its version first, so a newer
/// marker is reported as newer.
fn fields_of(fields: &str, comment: &Comment) -> Result<(u32, Requirements), PlanError> {
    let malformed = |reason: String| PlanError::Malformed {
        comment: comment.id.clone(),
        reason,
    };
    let value = |key: &str| {
        fields
            .split_whitespace()
            .find_map(|field| field.strip_prefix(key)?.strip_prefix('='))
            .ok_or_else(|| malformed(format!("its start marker has no `{key}`")))
    };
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
    if requirements.len() != 64
        || !requirements
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(malformed(
            "its `requirements` is not a SHA-256 digest".to_owned(),
        ));
    }
    Ok((number, Requirements(requirements.to_owned())))
}

#[cfg(test)]
mod tests {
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
        })
    }

    const PLAN: &str = "1. Add the sign-in route.\n2. Test it:\n\n```sh\ncargo test\n```";

    #[test]
    fn a_rendered_revision_reads_back_with_what_changed_from_the_one_before() {
        let requirements = Requirements::of("Sign in with Google.");
        let first = render(1, &requirements, PLAN, None, None);
        let [first] =
            <[_; 1]>::try_from(revisions(&[comment("c1", &first, false)]).unwrap()).unwrap();
        assert_eq!((first.number, first.plan.as_str()), (1, PLAN));
        assert_eq!(first.requirements, requirements);

        let changed = PLAN.replace("cargo test", "cargo nextest run");
        let second = render(
            2,
            &requirements,
            &changed,
            Some(&first),
            Some("승인이 필요합니다."),
        );
        assert!(second.starts_with("### 플랜 리비전 2\n"), "{second}");
        assert!(
            second.contains("#### 리비전 1에서 바뀐 것\n\n````diff\n"),
            "{second}"
        );
        assert!(
            second.contains("-cargo test\n+cargo nextest run\n"),
            "{second}"
        );
        assert!(second.ends_with("\n승인이 필요합니다.\n"), "{second}");
        let read = revisions(&[
            comment("c1", &render(1, &requirements, PLAN, None, None), false),
            comment("c2", "Looks good", false),
            comment("c3", &second, false),
        ])
        .unwrap();
        let numbers: Vec<(u32, &str)> = read
            .iter()
            .map(|revision| (revision.number, revision.plan.as_str()))
            .collect();
        assert_eq!(numbers, [(1, PLAN), (2, changed.as_str())]);
        assert_eq!(next_number(&read), 3);
    }

    #[test]
    fn a_deleted_revision_is_withdrawn_and_a_broken_one_is_refused() {
        let requirements = Requirements::of("");
        let posted = render(1, &requirements, PLAN, None, None);
        assert_eq!(revisions(&[comment("c1", &posted, true)]).unwrap(), []);

        for (broken, reason) in [
            (posted.replace(END, ""), "it has no end marker"),
            (
                format!("{posted}{posted}"),
                "it holds more than one start marker",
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
    fn a_plan_is_refused_when_blank_or_holding_a_marker() {
        assert!(matches!(plan_text(" \n "), Err(PlanError::Blank)));
        assert!(matches!(
            plan_text(&format!("step\n{END}\nmore")),
            Err(PlanError::Reserved)
        ));
        assert_eq!(plan_text("\n step \n").unwrap(), "step");
    }
}
