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
use crate::roadmap;
use crate::step_report;
use crate::work;

/// Where a checkout has read an issue's conversation up to: the issue's own comments by when the
/// latest read was written, and each thread its questions started by how far it was read. The
/// threads are read after the issue, so a reply there can be later than a comment written on the
/// issue in between, which a time shared by both would pass over.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct ReadPosition {
    /// When the latest of the issue's own comments read was written, to the second, as Multica
    /// gives it.
    at: Timestamp,
    /// The issue's own comments read that were written in that second, which a read from it gives
    /// again.
    ids: BTreeSet<String>,
    /// The questions the issue asked on other issues, whose threads are read with it.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    questions: BTreeSet<Question>,
    /// How far the thread of each question was read, by the question's comment. A question without
    /// one counts the replies written before `at` as read.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    threads: BTreeMap<String, Thread>,
    /// The activity of the issue and of each issue its questions were asked on, by issue id, as the
    /// listing taken before the read that reached this position said it.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    seen: BTreeMap<String, Timestamp>,
}

/// How far a checkout has read the thread one of its issue's questions started.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Thread {
    /// Not read yet: the replies written before this time count as read. It is where the issue's
    /// own comments were read up to before the position first moved past them knowing the question,
    /// since the comments read then say nothing of the thread.
    Before(Timestamp),
    /// The replies read in it.
    Read(BTreeSet<String>),
}

impl ReadPosition {
    /// Before any comment.
    const START: Self = Self {
        at: Timestamp::UNIX_EPOCH,
        ids: BTreeSet::new(),
        questions: BTreeSet::new(),
        threads: BTreeMap::new(),
        seen: BTreeMap::new(),
    };

    /// Whether `comment` was written after this position.
    fn precedes(&self, comment: &Comment) -> bool {
        comment.created_at > self.at
            || comment.created_at == self.at && !self.ids.contains(comment.id.as_ref())
    }

    /// Whether `reply`, in the thread of the question `asked`, was not read.
    fn precedes_reply(&self, asked: &Question, reply: &Comment) -> bool {
        match self.threads.get(&asked.comment) {
            Some(Thread::Read(read)) => !read.contains(reply.id.as_ref()),
            Some(Thread::Before(at)) => reply.created_at >= *at,
            None => reply.created_at >= self.at,
        }
    }

    /// The position after this one and every comment of `read`, the issue's own, knowing the
    /// questions those of them record. A thread not read yet keeps counting as read only the
    /// replies before this position.
    fn past<'a>(mut self, read: impl IntoIterator<Item = &'a Comment>) -> Self {
        let before = self.at;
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
        for asked in &self.questions {
            self.threads
                .entry(asked.comment.clone())
                .or_insert(Thread::Before(before));
        }
        self
    }
}

/// A new comment, and the question it answers when it is a reply in the thread of one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Heard {
    pub(crate) comment: Comment,
    pub(crate) answering: Option<Question>,
    /// The issue of the roadmap item the issue's work goes under, when it was written there.
    pub(crate) on_item: Option<IssueKey>,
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
    #[error("cannot keep where this checkout has read {issue} up to, in {path}: {cause}")]
    Kept {
        issue: IssueId,
        path: PathBuf,
        cause: io::Error,
    },
}

/// What a listing of the unfinished issues that record the repository, read just now, says of
/// them, or nothing when no listing was read.
///
/// It says when each issue was last active, by which a read passes over an issue nothing was written
/// on since the read before it. Multica sets an issue's activity to the time of every write on it, a
/// comment, a metadata key or a status, to the microsecond, so an issue whose activity is still what
/// the listing before that read said holds no comment that read did not see. Any other activity,
/// earlier or later, is read. An issue the listing does not hold is read.
///
/// It also holds the issues of roadmap items, among which a sub-issue's read finds its parent's: an
/// item issue records the repository while it is unfinished.
#[derive(Debug, Default)]
pub(crate) struct Listing {
    active: HashMap<String, Timestamp>,
    /// The item issues it holds, by id, or `None` when no listing was read.
    items: Option<HashMap<String, Issue>>,
}

impl Listing {
    /// What `issues`, as just listed, say.
    pub(crate) fn of<'a>(issues: impl IntoIterator<Item = &'a Issue> + Clone) -> Self {
        Self {
            active: issues
                .clone()
                .into_iter()
                .filter_map(|issue| Some((issue.id.to_string(), issue.last_activity_at?)))
                .collect(),
            items: Some(
                issues
                    .into_iter()
                    .filter(|issue| roadmap::item_key(issue).is_some())
                    .map(|issue| (issue.id.to_string(), issue.clone()))
                    .collect(),
            ),
        }
    }

    /// Whether `issue` is as active as `seen` holds it, by this listing, or else by `known`, its
    /// activity as it was read by itself.
    fn quiet(
        &self,
        issue: &str,
        known: Option<Timestamp>,
        seen: &BTreeMap<String, Timestamp>,
    ) -> bool {
        self.active
            .get(issue)
            .copied()
            .or(known)
            .is_some_and(|active| seen.get(issue) == Some(&active))
    }

    /// Records in `seen` what this listing, or else `known`, says of `issue`, which is read after it.
    fn note(&self, issue: &str, known: Option<Timestamp>, seen: &mut BTreeMap<String, Timestamp>) {
        if let Some(active) = self.active.get(issue).copied().or(known) {
            seen.insert(issue.to_owned(), active);
        }
    }

    /// The issue of the roadmap item `issue`'s work goes under, if its parent is one: found in the
    /// listing, or read when no listing was. The listing holds unfinished issues alone, so a parent
    /// it lacks that the checkout `git` has read before is read too, as one people ended while its
    /// work goes on; a parent never read costs no read.
    fn item(
        &self,
        git: &Git,
        multica: &Multica,
        issue: &Issue,
    ) -> Result<Option<Issue>, ReadError> {
        let Some(parent) = &issue.parent else {
            return Ok(None);
        };
        if let Some(items) = &self.items {
            if let Some(item) = items.get(parent.as_ref()) {
                return Ok(Some(item.clone()));
            }
            if !Held::keeps(git, parent)? {
                return Ok(None);
            }
        }
        Ok(Some(multica.issue(parent.as_ref())?)
            .filter(|parent| roadmap::item_key(parent).is_some()))
    }
}

/// Whether `comment` reports the issue's work, as a plan revision, a step report, a review summary
/// or a work verb's comment does, rather than saying something to the people and sessions
/// following it.
pub(crate) fn reports_work(comment: &Comment) -> bool {
    [
        plan_revision::KIND,
        step_report::KIND,
        pull_request::KIND,
        work::KIND,
    ]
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
/// first, to be marked read once shown. When `issue` is a sub-issue of a roadmap item's issue, that
/// issue's are read with them, from its own read position, which every sub-issue's checkout in the
/// clone shares. An issue whose activity `listing` gives as the listing before the last read gave it
/// is not asked for its comments. A question deleted on its issue is no longer read.
pub(crate) fn read_new(
    git: &Git,
    multica: &Multica,
    issue: &Issue,
    listing: &Listing,
) -> Result<Unread, ReadError> {
    let mut read = vec![read_one(git, multica, issue, listing, None)?];
    if let Some(item) = listing.item(git, multica, issue)? {
        read.push(read_one(git, multica, &item, listing, Some(&item.key))?);
    }
    let mut heard: Vec<Heard> = read
        .iter_mut()
        .flat_map(|(heard, _)| std::mem::take(heard))
        .collect();
    name_members(multica, &mut heard);
    heard.sort_by(|left, right| {
        (left.comment.created_at, &left.comment.id)
            .cmp(&(right.comment.created_at, &right.comment.id))
    });
    Ok(Unread {
        heard: heard
            .into_iter()
            .filter(|heard| shown(&heard.comment))
            .collect(),
        positions: read.into_iter().map(|(_, position)| position).collect(),
    })
}

/// What [`read_new`] reads of `issue` alone, written on the item issue `on_item` names when it is
/// one, and the read position it reaches, held.
fn read_one(
    git: &Git,
    multica: &Multica,
    issue: &Issue,
    listing: &Listing,
    on_item: Option<&IssueKey>,
) -> Result<(Vec<Heard>, (Held, ReadPosition)), ReadError> {
    let held = Held::hold(git, &issue.id)?;
    let position = match held.read()? {
        Some(position) => position,
        None => start(&multica.timeline(&issue.id)?),
    };
    // An item issue read by itself, out of the listing, gives its own activity.
    let known = on_item.and(issue.last_activity_at);
    let here: Vec<Comment> = if listing.quiet(issue.id.as_ref(), known, &position.seen) {
        Vec::new()
    } else {
        multica
            .comments_since(&issue.id, position.at)?
            .into_iter()
            .filter(|comment| position.precedes(comment))
            .collect()
    };
    let mut next = position.clone().past(&here);
    listing.note(issue.id.as_ref(), known, &mut next.seen);
    let mut heard: Vec<Heard> = here
        .into_iter()
        .map(|comment| Heard {
            comment,
            answering: None,
            on_item: on_item.cloned(),
        })
        .collect();
    for asked in next.questions.clone() {
        if listing.quiet(&asked.issue, None, &position.seen) {
            continue;
        }
        listing.note(&asked.issue, None, &mut next.seen);
        match multica.thread(&asked.issue_id(), &asked.comment_id())? {
            Some(thread) => {
                let replies: Vec<Comment> = thread
                    .into_iter()
                    .filter(|reply| reply.id.as_ref() != asked.comment)
                    .collect();
                next.threads.insert(
                    asked.comment.clone(),
                    Thread::Read(replies.iter().map(|reply| reply.id.to_string()).collect()),
                );
                heard.extend(
                    replies
                        .into_iter()
                        .filter(|reply| position.precedes_reply(&asked, reply))
                        .map(|reply| Heard {
                            comment: reply,
                            answering: Some(asked.clone()),
                            on_item: on_item.cloned(),
                        }),
                );
            }
            None => {
                next.questions.remove(&asked);
            }
        }
    }
    next.threads
        .retain(|comment, _| next.questions.iter().any(|asked| asked.comment == *comment));
    next.seen.retain(|id, _| {
        id == issue.id.as_ref() || next.questions.iter().any(|asked| asked.issue == *id)
    });
    Ok((heard, (held, next)))
}

/// New comments read and not yet marked read, with the read positions they reach held against the
/// checkout's other readers of those issues until they are marked read or dropped unread.
#[derive(Debug)]
pub(crate) struct Unread {
    heard: Vec<Heard>,
    positions: Vec<(Held, ReadPosition)>,
}

impl Unread {
    /// The comments, which stay unread for the next read until marked read.
    pub(crate) fn heard(&self) -> &[Heard] {
        &self.heard
    }

    /// Marks the comments read, giving them.
    pub(crate) fn mark_read(self) -> Result<Vec<Heard>, ReadError> {
        for (held, next) in &self.positions {
            held.write(next)?;
        }
        Ok(self.heard)
    }
}

/// The issue a worktree's branch records, with its new comments.
#[derive(Debug)]
pub(crate) struct IssueComments {
    key: IssueKey,
    unread: Unread,
}

/// What reading worktrees found in each, in the order git lists them: the issue its branch records
/// with its new comments, `None` for a worktree on no issue, or why it could not be read.
#[derive(Debug)]
pub(crate) struct WorktreeComments(Vec<(PathBuf, Result<Option<IssueComments>, ReadError>)>);

impl WorktreeComments {
    /// Marks read every comment read, which should be shown first, and says which worktrees could
    /// not be read or marked read.
    pub(crate) fn mark_read(self) -> Result<(), String> {
        let mut failed = String::new();
        for (root, read) in self.0 {
            let marked = read.and_then(|read| match read {
                Some(IssueComments { unread, .. }) => unread.mark_read().map(drop),
                None => Ok(()),
            });
            if let Err(error) = marked {
                let gap = if failed.is_empty() { "" } else { "\n" };
                let _ = writeln!(
                    failed,
                    "{gap}The new comments of the issue {} is on could not be read: {error}",
                    root.display()
                );
            }
        }
        if failed.is_empty() {
            Ok(())
        } else {
            Err(failed)
        }
    }
}

/// As `steprail new-comments` prints it: each issue's new comments under a line naming it, or
/// nothing when there is nothing new.
impl fmt::Display for WorktreeComments {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut text = String::new();
        for (_, read) in &self.0 {
            if let Ok(Some(IssueComments { key, unread })) = read
                && !unread.heard().is_empty()
            {
                let gap = if text.is_empty() { "" } else { "\n" };
                let _ = writeln!(
                    text,
                    "{gap}New comments on {key} that this checkout has not read, oldest first:"
                );
                describe_heard(&mut text, unread.heard());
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
    let listing = Listing::of(&recording);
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
                    .issue() else {
                        return Ok(None);
                    };
                    let unread = read_new(&worktree, multica, &issue, &listing)?;
                    Ok(Some(IssueComments {
                        key: issue.key,
                        unread,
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
                    on_item: None,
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

/// `comment` as a line naming it, its author, when it was written, the roadmap item's issue it was
/// written on when `on_item` names one, and what it replies to or the question it answers, followed
/// by its content indented.
pub(crate) fn describe_comment(
    text: &mut String,
    comment: &Comment,
    answering: Option<&Question>,
    on_item: Option<&IssueKey>,
) {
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
    if let Some(item) = on_item {
        let _ = write!(
            text,
            " on {item}, the issue of the roadmap item this work goes under"
        );
    }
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
        describe_comment(
            text,
            &heard.comment,
            heard.answering.as_ref(),
            heard.on_item.as_ref(),
        );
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
            threads: BTreeMap::new(),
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
#[derive(Debug)]
struct Held {
    issue: IssueId,
    path: PathBuf,
    _lock: File,
}

impl Held {
    /// Where the checkout `git` keeps its read positions.
    fn dir(git: &Git) -> Result<PathBuf, ReadError> {
        Ok(git.common_dir()?.join("steprail").join("new-comments"))
    }

    /// Whether the checkout `git` keeps a read position of `issue`, having read it before.
    fn keeps(git: &Git, issue: &IssueId) -> Result<bool, ReadError> {
        let path = Self::dir(git)?.join(issue.as_ref());
        path.try_exists().map_err(|cause| ReadError::Kept {
            issue: issue.clone(),
            path,
            cause,
        })
    }

    /// Waits for the checkout's other readers of `issue`, then holds its read position.
    fn hold(git: &Git, issue: &IssueId) -> Result<Self, ReadError> {
        let dir = Self::dir(git)?;
        let kept = |path: &PathBuf, cause| ReadError::Kept {
            issue: issue.clone(),
            path: path.clone(),
            cause,
        };
        fs::create_dir_all(&dir).map_err(|cause| kept(&dir, cause))?;
        let lock_path = dir.join(format!("{issue}.lock"));
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&lock_path)
            .map_err(|cause| kept(&lock_path, cause))?;
        lock.lock().map_err(|cause| kept(&lock_path, cause))?;
        Ok(Self {
            issue: issue.clone(),
            path: dir.join(issue.as_ref()),
            _lock: lock,
        })
    }

    fn kept(&self, cause: io::Error) -> ReadError {
        ReadError::Kept {
            issue: self.issue.clone(),
            path: self.path.clone(),
            cause,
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
    /// a branch, an issue as `issue-<id>.json`, a timeline as `timeline-<id>.json` or none, the
    /// comments since a time as `since-<id>.json` or none, and the members as Lee alone. Each call
    /// is appended to `calls`.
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
  "issue get "*) cat "$dir/issue-$3.json" ;;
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
            serde_json::json!({"id": format!("issue-{number}"), "identifier": format!("APP-{number}"), "number": number, "title": "", "description": null,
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

        let shown = "New comments on APP-1 that this checkout has not read, oldest first:\n\n- c1 by Lee at 2026-12-04T10:01:00Z:\n  Keep the label.\n";
        let unshown = of_worktrees(&checkout, &multica, true).unwrap();
        assert_eq!(unshown.to_string(), shown);
        drop(unshown);
        let first = of_worktrees(&checkout, &multica, true).unwrap();
        assert_eq!(
            first.to_string(),
            shown,
            "comments not marked read are read again"
        );
        first.mark_read().unwrap();
        let asked = |issue: &str| {
            fs::read_to_string(root.join("calls"))
                .unwrap()
                .matches(&format!("comment list {issue} "))
                .count()
        };
        assert_eq!((asked("issue-1"), asked("issue-2")), (2, 2));

        let again = of_worktrees(&checkout, &multica, true).unwrap();
        assert_eq!(again.to_string(), "");
        again.mark_read().unwrap();
        assert_eq!(
            (asked("issue-1"), asked("issue-2")),
            (2, 2),
            "an issue nothing was written on since the last read was asked for its comments"
        );
        let one =
            of_worktrees(&Git::discover(&root.join("one")).unwrap(), &multica, false).unwrap();
        assert_eq!(one.to_string(), "");
        one.mark_read().unwrap();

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
        assert_eq!((asked("issue-1"), asked("issue-2")), (3, 2));
    }

    /// A checkout at `root/work` and a `multica` beside it, which give an issue's comments since a
    /// time, and a question's thread on `issue-9`, as `since-<id>.json` gives them.
    fn checkout_and_multica(root: &Path) -> (Git, Multica) {
        let work = root.join("work");
        fs::create_dir(&work).unwrap();
        git(&work, &["init", "--quiet", "--initial-branch=main"]);
        let multica = root.join("multica");
        fs::write(&multica, FAKE_MULTICA).unwrap();
        fs::set_permissions(&multica, fs::Permissions::from_mode(0o755)).unwrap();
        (Git::discover(&work).unwrap(), Multica::new(multica))
    }

    fn app_1() -> Issue {
        Issue {
            id: IssueId::from("issue-1"),
            key: IssueKey::from("APP-1"),
            number: steprail_multica::IssueNumber::from(1),
            title: String::new(),
            description: String::new(),
            status: steprail_multica::StatusKey::todo(),
            project: None,
            priority: steprail_multica::Priority::None,
            assignee: None,
            parent: None,
            stage: None,
            blockers: Vec::new(),
            dependents: None,
            last_activity_at: None,
            metadata: BTreeMap::new(),
        }
    }

    fn asked_app_9() -> Question {
        Question {
            issue: "issue-9".to_owned(),
            key: "APP-9".to_owned(),
            comment: "q1".to_owned(),
        }
    }

    fn by_lee(id: &str, at: &str) -> serde_json::Value {
        serde_json::json!({"id": id, "author_type": "member", "author_id": "lee", "parent_id": null,
            "content": id, "created_at": at, "updated_at": at, "revision": 1})
    }

    fn heard_ids(heard: Vec<Heard>) -> Vec<String> {
        heard
            .into_iter()
            .map(|heard| heard.comment.id.to_string())
            .collect()
    }

    #[test]
    fn a_sub_issue_reads_its_roadmap_item_s_issue_whose_comments_its_siblings_then_have_read() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let (checkout, multica) = checkout_and_multica(root);
        let issue = |number: u32, parent: Option<&str>| Issue {
            id: IssueId::from(format!("issue-{number}").as_str()),
            key: IssueKey::from(format!("APP-{number}").as_str()),
            parent: parent.map(IssueId::from),
            ..app_1()
        };
        let mut item = issue(5, None);
        item.metadata.insert(
            roadmap::ITEM_KEY.to_owned(),
            steprail_multica::MetadataValue::String("sign-in".to_owned()),
        );
        let (first, second) = (issue(1, Some("issue-5")), issue(2, Some("issue-5")));
        fs::write(
            root.join("since-issue-5.json"),
            serde_json::json!([by_lee("i1", "2026-12-04T10:00:00Z")]).to_string(),
        )
        .unwrap();
        fs::write(
            root.join("since-issue-1.json"),
            serde_json::json!([by_lee("c1", "2026-12-04T10:01:00Z")]).to_string(),
        )
        .unwrap();
        let listing = Listing::of([&item, &first, &second]);

        let heard = read_new(&checkout, &multica, &first, &listing)
            .unwrap()
            .mark_read()
            .unwrap();
        let mut text = String::new();
        describe_heard(&mut text, &heard);
        assert_eq!(
            text,
            "\n- i1 by Lee at 2026-12-04T10:00:00Z on APP-5, the issue of the roadmap item this work goes under:\n  i1\n\n- c1 by Lee at 2026-12-04T10:01:00Z:\n  c1\n"
        );
        let read = |issue: &Issue, listing: &Listing| {
            heard_ids(
                read_new(&checkout, &multica, issue, listing)
                    .unwrap()
                    .mark_read()
                    .unwrap(),
            )
        };
        assert_eq!(read(&second, &listing), Vec::<String>::new());

        // Without a listing, the parent is read to tell whether it keeps an item.
        fs::write(
            root.join("since-issue-5.json"),
            serde_json::json!([
                by_lee("i1", "2026-12-04T10:00:00Z"),
                by_lee("i2", "2026-12-04T10:02:00Z")
            ])
            .to_string(),
        )
        .unwrap();
        fs::write(
            root.join("issue-issue-5.json"),
            serde_json::json!({"id": "issue-5", "identifier": "APP-5", "number": 5, "title": "Sign-in",
                "description": null, "status": "todo", "project_id": null, "metadata": {roadmap::ITEM_KEY: "sign-in"}})
            .to_string(),
        )
        .unwrap();
        assert_eq!(read(&second, &Listing::default()), ["i2"]);
        let calls = fs::read_to_string(root.join("calls")).unwrap();
        assert_eq!(calls.matches("issue get issue-5").count(), 1, "{calls}");
    }

    #[test]
    fn a_sub_issue_goes_on_reading_its_item_s_issue_once_people_ended_it_and_no_parent_it_never_read()
     {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let (checkout, multica) = checkout_and_multica(root);
        let issue = |number: u32, parent: Option<&str>| Issue {
            id: IssueId::from(format!("issue-{number}").as_str()),
            key: IssueKey::from(format!("APP-{number}").as_str()),
            parent: parent.map(IssueId::from),
            ..app_1()
        };
        let mut item = issue(5, None);
        item.metadata.insert(
            roadmap::ITEM_KEY.to_owned(),
            steprail_multica::MetadataValue::String("sign-in".to_owned()),
        );
        let (first, other) = (issue(1, Some("issue-5")), issue(3, Some("issue-7")));
        fs::write(
            root.join("since-issue-5.json"),
            serde_json::json!([by_lee("i1", "2026-12-04T10:00:00Z")]).to_string(),
        )
        .unwrap();
        let read = |issue: &Issue, listing: &Listing| {
            heard_ids(
                read_new(&checkout, &multica, issue, listing)
                    .unwrap()
                    .mark_read()
                    .unwrap(),
            )
        };
        assert_eq!(read(&first, &Listing::of([&item, &first, &other])), ["i1"]);

        // People end the item's issue, so the listing of unfinished issues no longer holds it.
        fs::write(
            root.join("since-issue-5.json"),
            serde_json::json!([
                by_lee("i1", "2026-12-04T10:00:00Z"),
                by_lee("i2", "2026-12-04T10:02:00Z")
            ])
            .to_string(),
        )
        .unwrap();
        fs::write(
            root.join("issue-issue-5.json"),
            serde_json::json!({"id": "issue-5", "identifier": "APP-5", "number": 5, "title": "Sign-in",
                "description": null, "status": "done", "project_id": null,
                "last_activity_at": "2026-12-04T10:02:00Z", "metadata": {roadmap::ITEM_KEY: "sign-in"}})
            .to_string(),
        )
        .unwrap();
        let ended = Listing::of([&first, &other]);
        assert_eq!(read(&first, &ended), ["i2"]);
        assert_eq!(read(&first, &ended), Vec::<String>::new());
        assert_eq!(read(&other, &ended), Vec::<String>::new());
        let calls = fs::read_to_string(root.join("calls")).unwrap();
        assert_eq!(
            [
                "issue get issue-5",
                "issue comment list issue-5",
                "issue get issue-7"
            ]
            .map(|call| calls.matches(call).count()),
            [2, 2, 0],
            "{calls}"
        );
    }

    #[test]
    fn a_comment_written_while_the_questions_are_read_is_read_the_next_time() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let (checkout, multica) = checkout_and_multica(root);
        Held::hold(&checkout, &app_1().id)
            .unwrap()
            .write(&ReadPosition {
                questions: BTreeSet::from([asked_app_9()]),
                ..ReadPosition::START
            })
            .unwrap();
        fs::write(
            root.join("since-issue-9.json"),
            serde_json::json!([
                by_lee("q1", "2026-12-04T10:00:00Z"),
                by_lee("r1", "2026-12-04T10:05:00Z")
            ])
            .to_string(),
        )
        .unwrap();
        let read = || {
            heard_ids(
                read_new(&checkout, &multica, &app_1(), &Listing::default())
                    .unwrap()
                    .mark_read()
                    .unwrap(),
            )
        };

        assert_eq!(read(), ["r1"]);
        // c1 was written before r1, but after the issue's own comments were listed.
        fs::write(
            root.join("since-issue-1.json"),
            serde_json::json!([by_lee("c1", "2026-12-04T10:03:00Z")]).to_string(),
        )
        .unwrap();
        assert_eq!(read(), ["c1"]);
        assert_eq!(read(), Vec::<String>::new());
    }

    #[test]
    fn a_thread_read_for_the_first_time_counts_the_replies_before_the_issue_s_position_as_read() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let (checkout, multica) = checkout_and_multica(root);
        let mut position = ReadPosition::START.past(&[comment("c1", 1_764_842_760)]);
        position.questions.insert(asked_app_9());
        Held::hold(&checkout, &app_1().id)
            .unwrap()
            .write(&position)
            .unwrap();
        fs::write(
            root.join("since-issue-9.json"),
            serde_json::json!([
                by_lee("q1", "2025-12-04T10:00:00Z"),
                by_lee("r1", "2025-12-04T10:05:00Z"),
                by_lee("r2", "2025-12-04T10:07:00Z")
            ])
            .to_string(),
        )
        .unwrap();

        assert_eq!(
            heard_ids(
                read_new(&checkout, &multica, &app_1(), &Listing::default())
                    .unwrap()
                    .mark_read()
                    .unwrap()
            ),
            ["r2"]
        );
    }

    #[test]
    fn a_question_learned_with_the_issue_s_comments_counts_only_the_replies_after_its_latest_report_unread()
     {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let (checkout, multica) = checkout_and_multica(root);
        let at = |minute: i64| 1_764_842_400 + minute * 60;
        let recorded = Comment {
            content: marker::block("asked", "version=0 issue=issue-9 key=APP-9 comment=q1"),
            ..comment("a1", at(0))
        };
        let reported = Comment {
            content: marker::block(step_report::KIND, "version=0"),
            ..comment("s1", at(6))
        };
        let timeline = [recorded, reported, comment("c1", at(10))].map(TimelineEntry::Comment);
        Held::hold(&checkout, &app_1().id)
            .unwrap()
            .write(&start(&timeline).past(comments_in(&timeline)))
            .unwrap();
        fs::write(
            root.join("since-issue-9.json"),
            serde_json::json!([
                by_lee("q1", "2025-12-04T10:00:00Z"),
                by_lee("r1", "2025-12-04T10:05:00Z"),
                by_lee("r2", "2025-12-04T10:07:00Z")
            ])
            .to_string(),
        )
        .unwrap();

        assert_eq!(
            heard_ids(
                read_new(&checkout, &multica, &app_1(), &Listing::default())
                    .unwrap()
                    .mark_read()
                    .unwrap()
            ),
            ["r2"]
        );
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
            resolved: false,
            revision: None,
        }
    }

    #[test]
    fn an_issue_is_quiet_only_while_its_activity_is_what_the_last_read_saw() {
        let seen_at: Timestamp = "2026-12-04T10:01:30.25Z".parse().unwrap();
        let seen = BTreeMap::from([("issue-1".to_owned(), seen_at)]);
        let listed = |active: &str| Listing {
            active: HashMap::from([("issue-1".to_owned(), active.parse::<Timestamp>().unwrap())]),
            items: Some(HashMap::new()),
        };
        assert!(listed("2026-12-04T10:01:30.25Z").quiet("issue-1", None, &seen));
        assert!(!listed("2026-12-04T10:01:30.250001Z").quiet("issue-1", None, &seen));
        assert!(!listed("2026-12-04T10:01:30.249999Z").quiet("issue-1", None, &seen));
        assert!(!Listing::default().quiet("issue-1", None, &seen));
        assert!(!listed("2026-12-04T10:01:30.25Z").quiet("issue-1", None, &BTreeMap::new()));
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
