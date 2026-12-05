//! Questions between issues: the step tools ask another issue on that issue, asking for answers in
//! the question's thread, where people answer as they always do, and record the question on the
//! asking issue, by which its checkouts find the thread and read the answers as new comments. A
//! question to an issue a person has started its assigned agent, as any comment of theirs does; the
//! record opens with `/note`, as it asks no one anything.

use std::fmt::Write as _;

use serde::{Deserialize, Serialize};
use steprail_multica::{
    COMMENT_MAX_CHARS, Comment, CommentId, Issue, IssueId, IssueKey, Multica, MulticaError,
};

use crate::issue_comment::{self, Ask};
use crate::marker;
use crate::sha256;

/// The marker kind that ends a question.
const QUESTION_KIND: &str = "question";
/// The marker kind that ends the record of a question on the issue that asked it.
const ASKED_KIND: &str = "asked";
/// The version of both markers' fields.
const VERSION: u32 = 0;

/// A question an issue asked on another issue, whose thread holds its answers.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct Question {
    /// The issue asked, by its id.
    pub(crate) issue: String,
    /// The issue asked, by its key, as what is shown names it.
    pub(crate) key: String,
    /// The question's comment on that issue.
    pub(crate) comment: String,
}

impl Question {
    /// The question that `comment`, on the issue that asked it, records, if it records one.
    pub(crate) fn recorded_in(comment: &Comment) -> Option<Self> {
        let found = marker::last(&comment.content, ASKED_KIND)?;
        let field = |key| marker::field(found.fields, key).map(str::to_owned);
        Some(Self {
            issue: field("issue")?,
            key: field("key")?,
            comment: field("comment")?,
        })
    }

    pub(crate) fn issue_id(&self) -> IssueId {
        IssueId::from(self.issue.as_str())
    }

    pub(crate) fn comment_id(&self) -> CommentId {
        CommentId::from(self.comment.as_str())
    }
}

/// Why a question was not asked, or not recorded.
#[derive(Debug, thiserror::Error)]
pub(crate) enum AskError {
    #[error("{0} cannot ask itself; ask the issue whose work holds the answer")]
    Itself(IssueKey),
    #[error("the question says nothing")]
    Empty,
    #[error(
        "the question's record on the asking issue would be {chars} characters long, more than the {COMMENT_MAX_CHARS} Multica takes; shorten the question"
    )]
    Long { chars: usize },
    #[error(transparent)]
    Multica(#[from] MulticaError),
    #[error(
        "asked {key} in comment {comment}, but could not record the question on {asking}, so no checkout reads its answers; ask again with the same words, which records it without asking twice: {error}"
    )]
    Unrecorded {
        key: IssueKey,
        comment: CommentId,
        asking: IssueKey,
        error: Box<MulticaError>,
    },
}

/// Asks `asked` `content` from `asking`: posts the question on `asked`, asking for answers in its
/// thread, and records it on `asking`, as a reply to `reply_to` when given, which a run started by
/// a comment must give. Asked again with the same words, neither is posted twice for 7 days.
pub(crate) fn ask(
    multica: &Multica,
    asking: &Issue,
    reply_to: Option<&CommentId>,
    asked: &Issue,
    content: &str,
) -> Result<Question, AskError> {
    if asked.id == asking.id {
        return Err(AskError::Itself(asking.key.clone()));
    }
    let content = content.trim();
    if content.is_empty() {
        return Err(AskError::Empty);
    }
    let unposted = Question {
        issue: asked.id.to_string(),
        key: asked.key.to_string(),
        comment: "0".repeat(COMMENT_ID_CHARS),
    };
    let chars = record(&unposted, content).chars().count();
    if chars > COMMENT_MAX_CHARS {
        return Err(AskError::Long { chars });
    }
    let posted = multica.comment_once(
        &asked.id,
        None,
        &question(asking, content),
        &key(&[
            QUESTION_KIND,
            asking.id.as_ref(),
            asked.id.as_ref(),
            content,
        ]),
    )?;
    let question = Question {
        issue: asked.id.to_string(),
        key: asked.key.to_string(),
        comment: posted.id.to_string(),
    };
    multica
        .comment_once(
            &asking.id,
            reply_to,
            &record(&question, content),
            &key(&[ASKED_KIND, posted.id.as_ref()]),
        )
        .map_err(|error| AskError::Unrecorded {
            key: asked.key.clone(),
            comment: posted.id.clone(),
            asking: asking.key.clone(),
            error: Box::new(error),
        })?;
    Ok(question)
}

/// How long a Multica comment id is: a UUID in its hyphenated form.
const COMMENT_ID_CHARS: usize = 36;

/// Whether `comment` records a question its issue asked elsewhere.
pub(crate) fn records_question(comment: &Comment) -> bool {
    marker::last(&comment.content, ASKED_KIND).is_some()
}

/// The idempotency key of the comment `parts` name.
fn key(parts: &[&str]) -> String {
    sha256::hex(parts.join("\n").as_bytes())
}

/// The question `asking` puts on another issue.
fn question(asking: &Issue, content: &str) -> String {
    let this = &asking.key;
    format!(
        "{}{content}\n\n묻는 이슈: [{this}](mention://issue/{})\n\n{}",
        issue_comment::opening(
            &format!("{this}의 작업에서 이 이슈에 묻습니다."),
            &[Ask {
                label: "답",
                items: vec![format!(
                    "이 댓글에 답글로 답합니다. {this}의 세션이 답글을 새 댓글로 읽습니다."
                )],
            }],
        ),
        asking.id,
        marker::block(
            QUESTION_KIND,
            &format!("version={VERSION} issue={}", asking.id)
        ),
    )
}

/// The record of `question` on the issue that asked it.
fn record(question: &Question, content: &str) -> String {
    let quoted = content.lines().fold(String::new(), |mut quoted, line| {
        let _ = writeln!(quoted, "> {line}");
        quoted
    });
    format!(
        "{}{quoted}\n답은 [{key}](mention://issue/{issue})의 문의 댓글 스레드에 달리고, 이 이슈의 세션이 새 댓글로 읽습니다.\n\n{}",
        issue_comment::opening(
            &issue_comment::note(&format!("{}에 물었습니다.", question.key)),
            &[]
        ),
        marker::block(
            ASKED_KIND,
            &format!(
                "version={VERSION} issue={} key={} comment={}",
                question.issue, question.key, question.comment
            )
        ),
        key = question.key,
        issue = question.issue,
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use steprail_multica::{IssueId, IssueKey, Priority, StatusKey};

    use super::*;

    fn issue(id: &str, key: &str) -> Issue {
        Issue {
            id: IssueId::from(id),
            key: IssueKey::from(key),
            number: steprail_multica::IssueNumber::from(
                key.rsplit_once('-').unwrap().1.parse::<u32>().unwrap(),
            ),
            title: String::new(),
            description: String::new(),
            status: StatusKey::todo(),
            project: None,
            priority: Priority::None,
            assignee: None,
            parent: None,
            stage: None,
            blockers: Vec::new(),
            dependents: None,
            last_activity_at: None,
            metadata: BTreeMap::new(),
        }
    }

    #[test]
    fn a_question_whose_record_multica_would_refuse_is_not_asked() {
        // A `multica` that cannot start: anything sent fails as not started, not as too long.
        let multica = Multica::new("/nonexistent/multica");
        let lines = "a\n".repeat(30_000);
        assert!(lines.chars().count() <= COMMENT_MAX_CHARS);
        let asked = ask(
            &multica,
            &issue("issue-1", "APP-1"),
            None,
            &issue("issue-2", "APP-2"),
            &lines,
        );
        assert!(
            matches!(asked, Err(AskError::Long { chars }) if chars > COMMENT_MAX_CHARS),
            "{asked:?}"
        );
        assert!(matches!(
            ask(
                &multica,
                &issue("issue-1", "APP-1"),
                None,
                &issue("issue-2", "APP-2"),
                "Which label?",
            ),
            Err(AskError::Multica(MulticaError::Spawn { .. }))
        ));
    }
}
