//! New comments: what a checkout has not yet read of its issue's conversation, the answers to the
//! questions the issue asked on other issues included. The step tools at a step boundary show them
//! to the session and mark them read, so every session and hook of one checkout reads each comment
//! once, whenever it was opened. A checkout keeps, for each issue, where it has read up to in its
//! git common directory, which its worktrees share; nothing is written to Multica, whose inbox read
//! state belongs to the person.

use std::collections::{BTreeSet, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::PathBuf;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use steprail_multica::{Actor, Comment, Issue, IssueId, Multica, MulticaError, TimelineEntry};

use crate::git::{Git, GitError};
use crate::marker;
use crate::plan_revision;
use crate::pull_request;
use crate::question::{self, Question};
use crate::step_report;

/// Where a checkout has read an issue's conversation up to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ReadPosition {
    /// When the latest comment read was written, to the second, as Multica gives it.
    at: Timestamp,
    /// The comments read that were written in that second, which a read from it gives again.
    ids: BTreeSet<String>,
    /// The questions the issue asked on other issues, whose threads are read with it.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    questions: BTreeSet<Question>,
}

impl ReadPosition {
    /// Before any comment.
    const START: Self = Self {
        at: Timestamp::UNIX_EPOCH,
        ids: BTreeSet::new(),
        questions: BTreeSet::new(),
    };

    /// Whether `comment` was written after this position.
    fn precedes(&self, comment: &Comment) -> bool {
        comment.created_at > self.at
            || comment.created_at == self.at && !self.ids.contains(comment.id.as_ref())
    }

    /// The position after this one and every comment of `read`, knowing the questions those of
    /// them on the issue record.
    fn past<'a>(mut self, read: impl IntoIterator<Item = &'a Comment>) -> Self {
        for comment in read {
            self.questions.extend(Question::recorded_in(comment));
            if comment.created_at > self.at {
                self.at = comment.created_at;
                self.ids.clear();
            }
            if comment.created_at == self.at {
                self.ids.insert(comment.id.to_string());
            }
        }
        self
    }
}

/// A new comment, and the question it answers when it is a reply in the thread of one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Heard {
    pub(crate) comment: Comment,
    pub(crate) answering: Option<Question>,
}

/// Why the new comments could not be read or marked read.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ReadError {
    #[error(transparent)]
    Git(#[from] GitError),
    #[error(transparent)]
    Multica(#[from] MulticaError),
    #[error("cannot keep where this checkout has read {issue} up to, in {path}: {source}")]
    Kept {
        issue: IssueId,
        path: PathBuf,
        source: io::Error,
    },
}

/// Whether `comment` reports the issue's work, as a plan revision, a step report or a review summary
/// does, rather than saying something to the people and sessions following it.
pub(crate) fn reports_work(comment: &Comment) -> bool {
    [plan_revision::KIND, step_report::KIND, pull_request::KIND]
        .into_iter()
        .any(|kind| marker::last(&comment.content, kind).is_some())
}

/// Makes sure the checkout `git` keeps a read position of `issue`: for one that has none, just after
/// the issue's latest plan revision, step report or review summary, or before its first comment
/// when it has none of them.
pub(crate) fn ensure(git: &Git, multica: &Multica, issue: &Issue) -> Result<(), ReadError> {
    let held = Held::hold(git, &issue.id)?;
    if held.read()?.is_none() {
        held.write(&start(&multica.timeline(&issue.id)?))?;
    }
    Ok(())
}

/// The comments on `issue` the checkout `git` has not read, and the replies to the questions it
/// asked, other than reports of its work, records of its questions and deleted comments, oldest
/// first, which it marks read. A question deleted on its issue is no longer read.
pub(crate) fn read_new(
    git: &Git,
    multica: &Multica,
    issue: &Issue,
) -> Result<Vec<Heard>, ReadError> {
    let held = Held::hold(git, &issue.id)?;
    let position = match held.read()? {
        Some(position) => position,
        None => start(&multica.timeline(&issue.id)?),
    };
    let here: Vec<Comment> = multica
        .comments_since(&issue.id, position.at)?
        .into_iter()
        .filter(|comment| position.precedes(comment))
        .collect();
    let mut next = position.clone().past(&here);
    let mut heard: Vec<Heard> = here
        .into_iter()
        .map(|comment| Heard {
            comment,
            answering: None,
        })
        .collect();
    for asked in next.questions.clone() {
        match multica.thread(&asked.issue_id(), &asked.comment_id())? {
            Some(thread) => heard.extend(
                thread
                    .into_iter()
                    .filter(|reply| reply.id.as_ref() != asked.comment && position.precedes(reply))
                    .map(|reply| Heard {
                        comment: reply,
                        answering: Some(asked.clone()),
                    }),
            ),
            None => {
                next.questions.remove(&asked);
            }
        }
    }
    next = next.past(heard.iter().map(|heard| &heard.comment));
    name_members(multica, &mut heard);
    held.write(&next)?;
    heard.sort_by(|left, right| {
        (left.comment.created_at, &left.comment.id)
            .cmp(&(right.comment.created_at, &right.comment.id))
    });
    Ok(heard
        .into_iter()
        .filter(|heard| shown(&heard.comment))
        .collect())
}

/// The replies to `questions`, which a run asked, that `heard` does not hold, oldest first, which
/// it then holds. A run reads no comment of its own issue, which Multica delivers to it.
pub(crate) fn answers(
    multica: &Multica,
    questions: &[Question],
    heard: &mut HashSet<String>,
) -> Result<Vec<Heard>, MulticaError> {
    let mut answers = Vec::new();
    for asked in questions {
        let Some(thread) = multica.thread(&asked.issue_id(), &asked.comment_id())? else {
            continue;
        };
        answers.extend(
            thread
                .into_iter()
                .filter(|reply| reply.id.as_ref() != asked.comment && shown(reply))
                .filter(|reply| heard.insert(reply.id.to_string()))
                .map(|reply| Heard {
                    comment: reply,
                    answering: Some(asked.clone()),
                }),
        );
    }
    name_members(multica, &mut answers);
    answers.sort_by(|left, right| {
        (left.comment.created_at, &left.comment.id)
            .cmp(&(right.comment.created_at, &right.comment.id))
    });
    Ok(answers)
}

/// Names the members who wrote `heard`, which a comment listing gives by their user id alone, from
/// the workspace's members, read only when one is unnamed. When they cannot be read, the comments
/// still show, their authors as members without names, since a comment marked read is not shown
/// again.
fn name_members(multica: &Multica, heard: &mut [Heard]) {
    let unnamed = |heard: &Heard| matches!(heard.comment.author, Actor::Member { name: None, .. });
    if !heard.iter().any(unnamed) {
        return;
    }
    let Ok(members) = multica.members() else {
        return;
    };
    for heard in heard {
        if let Actor::Member { user, name } = &mut heard.comment.author
            && name.is_none()
        {
            *name = members
                .iter()
                .find(|member| member.id == *user)
                .map(|member| member.name.clone());
        }
    }
}

/// Whether `comment` is shown as new: one that says something to the people and sessions
/// following the work, rather than a deleted one or a record Steprail keeps.
fn shown(comment: &Comment) -> bool {
    !comment.deleted && !reports_work(comment) && !question::records_question(comment)
}

/// Marks read every comment of `timeline`, `issue`'s, which was just shown.
pub(crate) fn read_all(
    git: &Git,
    issue: &IssueId,
    timeline: &[TimelineEntry],
) -> Result<(), ReadError> {
    let held = Held::hold(git, issue)?;
    let position = held.read()?.unwrap_or(ReadPosition::START);
    held.write(&position.past(comments_in(timeline)))
}

/// The position just after the latest report of the issue whose timeline is `timeline`, knowing
/// every question the issue asked.
fn start(timeline: &[TimelineEntry]) -> ReadPosition {
    let reported = comments_in(timeline)
        .filter(|comment| reports_work(comment))
        .map(|comment| comment.created_at)
        .max();
    let questions = comments_in(timeline)
        .filter_map(Question::recorded_in)
        .collect();
    match reported {
        Some(at) => ReadPosition {
            at,
            ids: comments_in(timeline)
                .filter(|comment| comment.created_at == at)
                .map(|comment| comment.id.to_string())
                .collect(),
            questions,
        },
        None => ReadPosition {
            questions,
            ..ReadPosition::START
        },
    }
}

fn comments_in(timeline: &[TimelineEntry]) -> impl Iterator<Item = &Comment> {
    timeline.iter().filter_map(|entry| match entry {
        TimelineEntry::Comment(comment) => Some(comment),
        TimelineEntry::StatusChanged(_) => None,
    })
}

/// The read position of one issue in one checkout, held against the checkout's other readers of it
/// until dropped.
struct Held {
    issue: IssueId,
    path: PathBuf,
    _lock: File,
}

impl Held {
    /// Waits for the checkout's other readers of `issue`, then holds its read position.
    fn hold(git: &Git, issue: &IssueId) -> Result<Self, ReadError> {
        let dir = git.common_dir()?.join("steprail").join("new-comments");
        let kept = |path: &PathBuf, source| ReadError::Kept {
            issue: issue.clone(),
            path: path.clone(),
            source,
        };
        fs::create_dir_all(&dir).map_err(|source| kept(&dir, source))?;
        let lock_path = dir.join(format!("{issue}.lock"));
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .map_err(|source| kept(&lock_path, source))?;
        lock.lock().map_err(|source| kept(&lock_path, source))?;
        Ok(Self {
            issue: issue.clone(),
            path: dir.join(issue.as_ref()),
            _lock: lock,
        })
    }

    fn kept(&self, source: io::Error) -> ReadError {
        ReadError::Kept {
            issue: self.issue.clone(),
            path: self.path.clone(),
            source,
        }
    }

    /// The position kept, or `None` when the checkout keeps none. One that cannot be read is
    /// refused rather than started over, which would show comments already read.
    fn read(&self) -> Result<Option<ReadPosition>, ReadError> {
        match fs::read_to_string(&self.path) {
            Ok(text) => serde_json::from_str(&text)
                .map(Some)
                .map_err(|error| self.kept(io::Error::new(io::ErrorKind::InvalidData, error))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(self.kept(error)),
        }
    }

    /// Keeps `position`, replacing the file whole so a reader never sees half of one.
    fn write(&self, position: &ReadPosition) -> Result<(), ReadError> {
        let json = serde_json::to_string(position).expect("a read position is plain data");
        let written = self.path.with_extension("new");
        fs::write(&written, json).map_err(|error| self.kept(error))?;
        fs::rename(&written, &self.path).map_err(|error| self.kept(error))
    }
}

#[cfg(test)]
mod tests {
    use steprail_multica::{Actor, CommentId};

    use super::*;

    fn comment(id: &str, second: i64) -> Comment {
        let at = Timestamp::UNIX_EPOCH + jiff::SignedDuration::from_secs(second);
        Comment {
            id: CommentId::from(id),
            author: Actor::System,
            parent: None,
            content: String::new(),
            created_at: at,
            updated_at: at,
            deleted: false,
            revision: None,
        }
    }

    #[test]
    fn a_position_counts_a_comment_of_its_own_second_read_only_by_its_id() {
        let position = ReadPosition::START.past(&[comment("c1", 5), comment("c2", 5)]);
        assert!(!position.precedes(&comment("c1", 5)));
        assert!(position.precedes(&comment("c3", 5)));
        assert!(!position.precedes(&comment("c0", 4)));
        assert!(position.precedes(&comment("c4", 6)));
        let later = position.past(&[comment("c3", 5), comment("c4", 6)]);
        assert_eq!(
            (
                later.at.as_second(),
                later.ids.into_iter().collect::<Vec<_>>()
            ),
            (6, vec!["c4".to_owned()])
        );
    }
}
