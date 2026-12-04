//! New comments: what a checkout has not yet read of its issue's conversation, the answers to the
//! questions the issue asked on other issues included. The step tools at a step boundary show them
//! to the session and mark them read, so every session and hook of one checkout reads each comment
//! once, whenever it was opened. A checkout keeps, for each issue, where it has read up to in its
//! git common directory, which its worktrees share; nothing is written to Multica, whose inbox read
//! state belongs to the person.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::{self, Write as _};
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::PathBuf;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use steprail_multica::{
    Actor, Comment, Issue, IssueId, IssueKey, Multica, MulticaError, TimelineEntry,
};

use crate::git::{Git, GitError};
use crate::issue_branch::{self, BranchError};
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
    /// The activity of the issue and of each issue its questions were asked on, by issue id, as the
    /// listing taken before the read that reached this position said it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    seen: BTreeMap<String, Timestamp>,
}

impl ReadPosition {
    /// Before any comment.
    const START: Self = Self {
        at: Timestamp::UNIX_EPOCH,
        ids: BTreeSet::new(),
        questions: BTreeSet::new(),
        seen: BTreeMap::new(),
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
    #[error(transparent)]
    Branch(#[from] BranchError),
    #[error("cannot keep where this checkout has read {issue} up to, in {path}: {source}")]
    Kept {
        issue: IssueId,
        path: PathBuf,
        source: io::Error,
    },
}

/// When issues were last active, as a listing read just now says, by which a read passes over an
/// issue nothing was written on since the read before it. Multica sets an issue's activity to the
/// time of every write on it, a comment, a metadata key or a status, to the microsecond, so an issue
/// whose activity is still what the listing before that read said holds no comment that read did not
/// see. Any other activity, earlier or later, is read. An issue the listing does not hold is read.
#[derive(Debug, Default)]
pub(crate) struct Activity(HashMap<String, Timestamp>);

impl Activity {
    /// What `issues`, as just listed, say.
    pub(crate) fn of<'a>(issues: impl IntoIterator<Item = &'a Issue>) -> Self {
        Self(
            issues
                .into_iter()
                .filter_map(|issue| Some((issue.id.to_string(), issue.last_activity_at?)))
                .collect(),
        )
    }

    /// Whether `issue` is as active as `seen` holds it.
    fn quiet(&self, issue: &str, seen: &BTreeMap<String, Timestamp>) -> bool {
        self.0
            .get(issue)
            .is_some_and(|active| seen.get(issue) == Some(active))
    }

    /// Records in `seen` what this listing says of `issue`, which is read after it.
    fn note(&self, issue: &str, seen: &mut BTreeMap<String, Timestamp>) {
        if let Some(active) = self.0.get(issue) {
            seen.insert(issue.to_owned(), *active);
        }
    }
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
/// first, which it marks read. An issue whose activity `activity` gives as the listing before the
/// last read gave it is not asked for its comments. A question deleted on its issue is no longer read.
pub(crate) fn read_new(
    git: &Git,
    multica: &Multica,
    issue: &Issue,
    activity: &Activity,
) -> Result<Vec<Heard>, ReadError> {
    let held = Held::hold(git, &issue.id)?;
    let position = match held.read()? {
        Some(position) => position,
        None => start(&multica.timeline(&issue.id)?),
    };
    let here: Vec<Comment> = if activity.quiet(issue.id.as_ref(), &position.seen) {
        Vec::new()
    } else {
        multica
            .comments_since(&issue.id, position.at)?
            .into_iter()
            .filter(|comment| position.precedes(comment))
            .collect()
    };
    let mut next = position.clone().past(&here);
    activity.note(issue.id.as_ref(), &mut next.seen);
    let mut heard: Vec<Heard> = here
        .into_iter()
        .map(|comment| Heard {
            comment,
            answering: None,
        })
        .collect();
    for asked in next.questions.clone() {
        if activity.quiet(&asked.issue, &position.seen) {
            continue;
        }
        activity.note(&asked.issue, &mut next.seen);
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
    next.seen.retain(|id, _| {
        id == issue.id.as_ref() || next.questions.iter().any(|asked| asked.issue == *id)
    });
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

/// The issue a worktree's branch records, with its new comments.
#[derive(Debug)]
pub(crate) struct IssueComments {
    pub(crate) key: IssueKey,
    pub(crate) heard: Vec<Heard>,
}

/// What reading worktrees found in each, in the order git lists them: the issue its branch records
/// with its new comments, `None` for a worktree on no issue, or why it could not be read.
#[derive(Debug)]
pub(crate) struct WorktreeComments(Vec<(PathBuf, Result<Option<IssueComments>, ReadError>)>);

impl WorktreeComments {
    /// How many worktrees could not be read.
    pub(crate) fn failed(&self) -> usize {
        self.0.iter().filter(|(_, read)| read.is_err()).count()
    }
}

/// As `steprail new-comments` prints it: each issue's new comments under a line naming it, and each
/// worktree that could not be read, or nothing when there is nothing new.
impl fmt::Display for WorktreeComments {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut text = String::new();
        for (root, read) in &self.0 {
            let gap = if text.is_empty() { "" } else { "\n" };
            match read {
                Ok(Some(IssueComments { key, heard })) if !heard.is_empty() => {
                    let _ = writeln!(
                        text,
                        "{gap}New comments on {key} that this checkout has not read, oldest first:"
                    );
                    describe_heard(&mut text, heard);
                }
                Ok(_) => {}
                Err(error) => {
                    let _ = writeln!(
                        text,
                        "{gap}The new comments of the issue {} is on could not be read: {error}",
                        root.display()
                    );
                }
            }
        }
        f.write_str(&text)
    }
}

/// The new comments of the issue each worktree's branch records: the worktree of `git` alone, or
/// every worktree of its clone when `every` is set, read with what one listing of the unfinished
/// issues that record the repository says of their activity. A worktree on no branch, or on one no
/// issue records, holds none. A worktree that cannot be read does not keep the others from it.
pub(crate) fn of_worktrees(
    git: &Git,
    multica: &Multica,
    every: bool,
) -> Result<WorktreeComments, ReadError> {
    let repository = git.repository()?;
    let catalog = multica.status_catalog()?;
    let recording = issue_branch::recording(multica, &repository, &catalog.unfinished())?;
    let activity = Activity::of(&recording);
    let roots = if every {
        git.worktrees()?
    } else {
        vec![git.root().to_path_buf()]
    };
    Ok(WorktreeComments(
        roots
            .into_iter()
            .filter(|root| root.is_dir())
            .map(|root| {
                let read = (|| {
                    let worktree = Git::discover(&root)?;
                    let Some(branch) = worktree.current_branch()? else {
                        return Ok(None);
                    };
                    let Some(issue) = issue_branch::issue_on_listed(
                        multica,
                        &catalog,
                        &recording,
                        &branch,
                        &repository,
                    )?
                    else {
                        return Ok(None);
                    };
                    let heard = read_new(&worktree, multica, &issue, &activity)?;
                    Ok(Some(IssueComments {
                        key: issue.key,
                        heard,
                    }))
                })();
                (root, read)
            })
            .collect(),
    ))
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

/// `comment` as a line naming it, its author, when it was written and what it replies to, or the
/// question it answers, followed by its content indented.
pub(crate) fn describe_comment(text: &mut String, comment: &Comment, answering: Option<&Question>) {
    let author = match &comment.author {
        Actor::Member {
            name: Some(name), ..
        } => name.as_str(),
        Actor::Member { name: None, .. } => "a member",
        Actor::Agent(_) => "an agent",
        Actor::System => "Multica",
        Actor::Other(kind) => kind.as_str(),
    };
    let _ = write!(
        text,
        "\n- {} by {author} at {}",
        comment.id, comment.created_at
    );
    match (answering, &comment.parent) {
        (Some(question), _) => {
            let _ = write!(
                text,
                ", answering the question {} asked on {}",
                question.comment, question.key
            );
        }
        (None, Some(parent)) => {
            let _ = write!(text, ", replying to {parent}");
        }
        (None, None) => {}
    }
    text.push_str(":\n");
    for line in comment.content.trim().lines() {
        let _ = writeln!(text, "  {line}");
    }
}

/// Each of `heard`, as [`describe_comment`] says it, naming the question it answers.
pub(crate) fn describe_heard(text: &mut String, heard: &[Heard]) {
    for heard in heard {
        describe_comment(text, &heard.comment, heard.answering.as_ref());
    }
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
            seen: BTreeMap::new(),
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
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;
    use std::process::Command;

    use steprail_multica::{Actor, CommentId};

    use super::*;

    /// A `multica` that lists the issues recording a repository as `recording.json`, no issue for
    /// a branch, a timeline as `timeline-<id>.json` or none, the comments since a time as
    /// `since-<id>.json` or none, and the members as Lee alone. Each call is appended to `calls`.
    const FAKE_MULTICA: &str = r#"#!/bin/sh
dir="$(dirname "$0")"
echo "$*" >> "$dir/calls"
case "$1 $2 $3" in
  "issue-status list "*) printf '%s' '[{"key": "todo", "category": "todo"}]' ;;
  "issue list "*)
    case "$*" in
      *steprail.repository=*) cat "$dir/recording.json" ;;
      *) printf '{"issues": [], "has_more": false}' ;;
    esac ;;
  "issue timeline "*) cat "$dir/timeline-$3.json" 2>/dev/null || echo '[]' ;;
  "issue comment list") cat "$dir/since-$4.json" 2>/dev/null || echo '[]' ;;
  "workspace member list") printf '%s' '[{"user_id": "lee", "name": "Lee"}]' ;;
  *) echo "unexpected: $*" >&2; exit 1 ;;
esac
"#;

    fn git(dir: &Path, args: &[&str]) {
        let output = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
    }

    /// A clone of a new remote at `root/work` with one commit, and two worktrees beside it on the
    /// branches of APP-1 and APP-2.
    fn clone_with_two_issue_worktrees(root: &Path) -> PathBuf {
        git(
            root,
            &[
                "init",
                "--quiet",
                "--bare",
                "--initial-branch=main",
                "remote.git",
            ],
        );
        git(root, &["clone", "--quiet", "remote.git", "work"]);
        let work = root.join("work");
        git(
            &work,
            &[
                "-c",
                "user.name=Someone",
                "-c",
                "user.email=someone@example.com",
                "commit",
                "--quiet",
                "--allow-empty",
                "--message",
                "start",
            ],
        );
        git(
            &work,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "steprail/APP-1",
                "../one",
            ],
        );
        git(
            &work,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "steprail/APP-2",
                "../two",
            ],
        );
        work
    }

    /// Lists APP-1, last active at `first`, and APP-2, last active at `second`, as the unfinished
    /// issues recording the repository.
    fn list_recording(root: &Path, first: &str, second: &str) {
        let issue = |number: u32, active: &str| {
            serde_json::json!({"id": format!("issue-{number}"), "identifier": format!("APP-{number}"), "title": "", "description": null,
                "status": "todo", "project_id": null, "last_activity_at": active,
                "metadata": {"steprail.branch": format!("steprail/APP-{number}")}})
        };
        fs::write(
            root.join("recording.json"),
            serde_json::json!({"issues": [issue(1, first), issue(2, second)], "has_more": false})
                .to_string(),
        )
        .unwrap();
    }

    #[test]
    fn every_worktree_shows_each_new_comment_once_and_a_quiet_issue_is_not_asked() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let work = clone_with_two_issue_worktrees(root);
        list_recording(root, "2026-12-04T10:01:30.25Z", "2026-12-04T10:00:00Z");
        fs::write(
            root.join("since-issue-1.json"),
            serde_json::json!([{"id": "c1", "author_type": "member", "author_id": "lee", "parent_id": null, "content": "Keep the label.",
                "created_at": "2026-12-04T10:01:00Z", "updated_at": "2026-12-04T10:01:00Z", "revision": 1}])
            .to_string(),
        )
        .unwrap();
        let multica = root.join("multica");
        fs::write(&multica, FAKE_MULTICA).unwrap();
        fs::set_permissions(&multica, fs::Permissions::from_mode(0o755)).unwrap();
        let multica = Multica::new(multica);
        let checkout = Git::discover(&work).unwrap();

        let first = of_worktrees(&checkout, &multica, true).unwrap();
        assert_eq!(first.failed(), 0);
        assert_eq!(
            first.to_string(),
            "New comments on APP-1 that this checkout has not read, oldest first:\n\n- c1 by Lee at 2026-12-04T10:01:00Z:\n  Keep the label.\n"
        );
        let asked = |issue: &str| {
            fs::read_to_string(root.join("calls"))
                .unwrap()
                .matches(&format!("comment list {issue} "))
                .count()
        };
        assert_eq!((asked("issue-1"), asked("issue-2")), (1, 1));

        let again = of_worktrees(&checkout, &multica, true).unwrap();
        assert_eq!(again.to_string(), "");
        assert_eq!(
            (asked("issue-1"), asked("issue-2")),
            (1, 1),
            "an issue nothing was written on since the last read was asked for its comments"
        );
        let one =
            of_worktrees(&Git::discover(&root.join("one")).unwrap(), &multica, false).unwrap();
        assert_eq!(one.to_string(), "");

        list_recording(root, "2026-12-04T10:02:00.5Z", "2026-12-04T10:00:00Z");
        fs::write(
            root.join("since-issue-1.json"),
            serde_json::json!([{"id": "c1", "author_type": "member", "author_id": "lee", "parent_id": null, "content": "Keep the label.",
                "created_at": "2026-12-04T10:01:00Z", "updated_at": "2026-12-04T10:01:00Z", "revision": 1},
                {"id": "c2", "author_type": "member", "author_id": "lee", "parent_id": null, "content": "Drop it after all.",
                "created_at": "2026-12-04T10:02:00Z", "updated_at": "2026-12-04T10:02:00Z", "revision": 1}])
            .to_string(),
        )
        .unwrap();
        let after = of_worktrees(&checkout, &multica, true).unwrap();
        assert_eq!(
            after.to_string(),
            "New comments on APP-1 that this checkout has not read, oldest first:\n\n- c2 by Lee at 2026-12-04T10:02:00Z:\n  Drop it after all.\n"
        );
        assert_eq!((asked("issue-1"), asked("issue-2")), (2, 1));
    }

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
    fn an_issue_is_quiet_only_while_its_activity_is_what_the_last_read_saw() {
        let seen_at: Timestamp = "2026-12-04T10:01:30.25Z".parse().unwrap();
        let seen = BTreeMap::from([("issue-1".to_owned(), seen_at)]);
        let listed = |active: &str| {
            Activity(HashMap::from([(
                "issue-1".to_owned(),
                active.parse::<Timestamp>().unwrap(),
            )]))
        };
        assert!(listed("2026-12-04T10:01:30.25Z").quiet("issue-1", &seen));
        assert!(!listed("2026-12-04T10:01:30.250001Z").quiet("issue-1", &seen));
        assert!(!listed("2026-12-04T10:01:30.249999Z").quiet("issue-1", &seen));
        assert!(!Activity::default().quiet("issue-1", &seen));
        assert!(!listed("2026-12-04T10:01:30.25Z").quiet("issue-1", &BTreeMap::new()));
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
