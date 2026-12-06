//! `steprail branches`: brings the issue each branch records to where the work on the branch stands,
//! as the command the repository's contract declares reads it from git, by the work verbs' rules,
//! without a checkout of the branch. The repository says what is true; the run keeps the board to
//! it, writes only what changed, and says so on the issue when it moves back a status someone moved
//! by hand. A branch the repository cannot tell about is left as it is.

use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::fs::{File, OpenOptions, TryLockError};
use std::io;
use std::process::Command;
use std::time::Duration;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use steprail_contract::{
    BranchFact, BranchFacts, BranchFactsError, BranchesCommand, ContractError, PullRequestCommand,
    RepoContract, RequirementsCommand,
};
use steprail_multica::{Issue, IssueKey, MetadataValue, Multica, MulticaError, Project, StatusKey};
use steprail_process::{Captured, output_within};

use crate::base_branch::{self, BaseBranch, BaseBranchError, ProjectError};
use crate::git::{CommitSha, Git, GitError};
use crate::issue_branch;
use crate::issue_comment;
use crate::marker;
use crate::output;
use crate::publish::{PublishError, Reads};
use crate::sha256;
use crate::timeout::Failed;
use crate::work::{self, Call, Change, Start, Verb, WorkError};

/// The metadata key an issue records under what a run last brought it to.
const BROUGHT_KEY: &str = "steprail.branch_state";

/// What a run is asked.
#[derive(Debug, Clone, Default)]
pub(crate) struct Asked {
    /// The project whose base branch the contract is read at, by title or id; else the one project
    /// that lists the repository.
    pub(crate) project: Option<String>,
    /// Read the branches and the board, say what would be written, and write nothing.
    pub(crate) dry_run: bool,
}

/// Why a run wrote nothing.
#[derive(Debug, thiserror::Error)]
pub(crate) enum BranchesError {
    #[error(transparent)]
    Git(#[from] GitError),
    #[error(transparent)]
    Multica(#[from] MulticaError),
    #[error(transparent)]
    BaseBranch(#[from] BaseBranchError),
    #[error(transparent)]
    Project(#[from] ProjectError),
    #[error(transparent)]
    Publish(#[from] PublishError),
    #[error("cannot hold {}: {cause}", path.display())]
    Hold {
        path: std::path::PathBuf,
        cause: io::Error,
    },
    #[error("the base branch `{branch}` has no `{file}` at {head}, so it declares no branches command", file = RepoContract::FILE)]
    NoContract { branch: String, head: CommitSha },
    #[error("`{file}` on the base branch `{branch}` at {head} cannot be read: {cause}", file = RepoContract::FILE)]
    Contract {
        branch: String,
        head: CommitSha,
        cause: ContractError,
    },
    #[error(
        "`{file}` on the base branch `{branch}` at {head} declares no `[branches]` command",
        file = RepoContract::FILE
    )]
    NoCommand { branch: String, head: CommitSha },
    #[error("the branches command could not be started: {0}")]
    Spawn(io::Error),
    #[error("the branches command {failed}; nothing was written. Its output:\n{output}")]
    Failed { failed: Failed, output: String },
    #[error(
        "the branches command printed what is not `{file}`; nothing was written:\n{cause}",
        file = BranchFacts::schema_file()
    )]
    Unreadable { cause: BranchFactsError },
    #[error("the branches command left branches it was given unanswered; nothing was written:\n{}", .0.join("\n"))]
    Unanswered(Vec<String>),
}

/// What a run did, or would do, to each branch's issue.
#[derive(Debug)]
pub(crate) enum Kept {
    /// Another run holds this checkout.
    Busy,
    /// What a dry run would write.
    Planned(Vec<(String, Step)>),
    /// What a run wrote.
    Written(Vec<(String, Did)>),
}

/// What a branch's issue asks for, as read before anything is written.
#[derive(Debug)]
pub(crate) enum Step {
    Bring(Box<Bringing>),
    /// The repository cannot tell: nothing is written.
    Unknown,
    /// No unfinished issue of the repository records the branch: a run creates none.
    Untracked,
    Failed(String),
}

/// An issue a run brings to what `call` asks, `state` as the repository named it, which moves its
/// status as `change` says. `before` is what the run last brought it to; when that was the same state
/// and the status moves, someone moved it by hand and the run says it moves it back.
#[derive(Debug)]
pub(crate) struct Bringing {
    issue: Issue,
    call: Call,
    state: &'static str,
    change: Change,
    before: Option<Brought>,
}

/// What a run did to a branch's issue.
#[derive(Debug)]
pub(crate) enum Did {
    Brought {
        worked: Box<work::Worked>,
        /// The status someone had moved the issue to by hand, which the run moved it back from.
        moved_back: Option<StatusKey>,
    },
    Unknown,
    Untracked,
    Failed(String),
}

/// What a run last brought an issue to, kept on it so the next run tells its own moves from
/// someone else's and leaves a comment it left once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Brought {
    state: String,
    /// The idempotency key of the comment it left, if it left one.
    comment: Option<String>,
    at: Timestamp,
}

impl Bringing {
    /// Whether the run moves back a status someone moved by hand.
    fn moves_back(&self) -> bool {
        matches!(self.change, Change::Moved { .. })
            && self
                .before
                .as_ref()
                .is_some_and(|before| before.state == self.state)
    }
}

/// Brings the issue each branch of the checkout `git`'s repository records to where its work stands,
/// as the repository's branches command says, as `asked`, at `now`.
pub(crate) fn run(
    git: &Git,
    multica: &Multica,
    asked: &Asked,
    now: Timestamp,
) -> Result<Kept, BranchesError> {
    let Some(_held) = hold(git)? else {
        return Ok(Kept::Busy);
    };
    let mut reads = Reads::new(multica, git)?;
    let project = match &asked.project {
        Some(name) => Project::named(&multica.projects()?, name)?,
        None => base_branch::sole_project(multica, reads.repository())?,
    };
    let base_branch = BaseBranch::of_project(multica, git, Some(&project.id))?;
    let branch = base_branch.name();
    git.fetch_branches(&[branch])?;
    let head = git.fetched_head(branch)?;
    let contract = match git.file_at(&head, RepoContract::FILE)? {
        None => {
            return Err(BranchesError::NoContract {
                branch: branch.to_owned(),
                head,
            });
        }
        Some(text) => RepoContract::parse(&text).map_err(|cause| BranchesError::Contract {
            branch: branch.to_owned(),
            head: head.clone(),
            cause,
        })?,
    };
    let Some(command) = &contract.branches else {
        return Err(BranchesError::NoCommand {
            branch: branch.to_owned(),
            head,
        });
    };
    let tracked = tracked(reads.recording());
    let facts = listed(git, command, branch, &head, tracked.keys())?;
    let answered: Vec<&str> = facts.branches.iter().map(BranchFact::branch).collect();
    let unanswered: Vec<String> = tracked
        .keys()
        .filter(|tracked| !answered.contains(&tracked.as_str()))
        .map(|tracked| format!("`{tracked}` was given but is not answered"))
        .collect();
    if !unanswered.is_empty() {
        return Err(BranchesError::Unanswered(unanswered));
    }
    let steps: Vec<(String, Step)> = facts
        .branches
        .into_iter()
        .map(|fact| {
            let branch = fact.branch().to_owned();
            let step = step(
                multica,
                &reads,
                fact,
                tracked.get(&branch).map(Vec::as_slice),
            )
            .unwrap_or_else(|error| Step::Failed(error.to_string()));
            (branch, step)
        })
        .collect();
    if asked.dry_run {
        return Ok(Kept::Planned(steps));
    }
    Ok(Kept::Written(
        steps
            .into_iter()
            .map(|(branch, step)| {
                let did = apply(multica, &mut reads, &branch, step, now)
                    .unwrap_or_else(|error| Did::Failed(error.to_string()));
                (branch, did)
            })
            .collect(),
    ))
}

/// Holds the checkout `git` for one run, or `None` while another run holds it.
fn hold(git: &Git) -> Result<Option<File>, BranchesError> {
    let dir = git.common_dir()?.join("steprail");
    let path = dir.join("branches.lock");
    let held = |cause| BranchesError::Hold {
        path: path.clone(),
        cause,
    };
    std::fs::create_dir_all(&dir).map_err(held)?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&path)
        .map_err(held)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(cause)) => Err(held(cause)),
    }
}

/// The unfinished issues among `recording` by the branches they record.
fn tracked(recording: &[Issue]) -> BTreeMap<String, Vec<Issue>> {
    let mut tracked: BTreeMap<String, Vec<Issue>> = BTreeMap::new();
    for issue in recording {
        if let Ok(Some(branch)) = issue_branch::recorded(issue) {
            tracked
                .entry(branch.to_owned())
                .or_default()
                .push(issue.clone());
        }
    }
    tracked
}

/// What `command` prints, given the `tracked` branches, for the base branch `branch` at `head`.
fn listed<'a>(
    git: &Git,
    command: &BranchesCommand,
    branch: &str,
    head: &CommitSha,
    tracked: impl Iterator<Item = &'a String>,
) -> Result<BranchFacts, BranchesError> {
    let mut run = Command::new("sh");
    run.arg("-c")
        .arg(command.run.as_ref())
        .current_dir(git.root())
        .env(PullRequestCommand::BASE_BRANCH_VARIABLE, branch)
        .env(
            RequirementsCommand::BASE_BRANCH_HEAD_VARIABLE,
            head.to_string(),
        );
    let input = tracked.fold(String::new(), |mut input, branch| {
        input.push_str(branch);
        input.push('\n');
        input
    });
    let limit =
        Duration::try_from(command.timeout.duration()).expect("a timeout is a positive duration");
    match output_within(&mut run, Some(input.as_bytes()), limit).map_err(BranchesError::Spawn)? {
        Captured::TimedOut => Err(BranchesError::Failed {
            failed: Failed::TimedOut(command.timeout),
            output: String::new(),
        }),
        Captured::Exited(printed) if printed.status.success() => {
            BranchFacts::parse(&String::from_utf8_lossy(&printed.stdout))
                .map_err(|cause| BranchesError::Unreadable { cause })
        }
        Captured::Exited(printed) => {
            let mut written = printed.stdout;
            written.extend(printed.stderr);
            Err(BranchesError::Failed {
                failed: Failed::Exited(printed.status),
                output: output::tail(&written),
            })
        }
    }
}

/// What `fact` asks of `issues`, the unfinished issues that record its branch.
fn step(
    multica: &Multica,
    reads: &Reads<'_>,
    fact: BranchFact,
    issues: Option<&[Issue]>,
) -> Result<Step, WorkError> {
    let issue = match issues {
        None | Some([]) => return Ok(Step::Untracked),
        Some([issue]) => issue,
        Some(several) => {
            let keys: Vec<&str> = several.iter().map(|issue| issue.key.as_ref()).collect();
            return Ok(Step::Failed(format!(
                "several unfinished issues record it ({}); cancel all but one",
                keys.join(", ")
            )));
        }
    };
    let Some((call, state)) = called(fact) else {
        return Ok(Step::Unknown);
    };
    let change = work::planned_change(multica, reads.catalog(), issue, &call.verb)?;
    Ok(Step::Bring(Box::new(Bringing {
        issue: issue.clone(),
        call,
        state,
        change,
        before: brought_before(issue),
    })))
}

/// The call of the work verb `fact` stands for, with the state's name, or `None` for `unknown`.
fn called(fact: BranchFact) -> Option<(Call, &'static str)> {
    let call = |verb, message, commit| Call {
        verb,
        expected_branch: None,
        message,
        commit,
    };
    Some(match fact {
        BranchFact::Working {
            message, commit, ..
        } => (
            call(Verb::Start(Start::default()), message, commit),
            "working",
        ),
        BranchFact::Review {
            round,
            pull_request,
            message,
            commit,
            ..
        } => (
            call(
                Verb::Review {
                    round,
                    pull_request,
                },
                message,
                commit,
            ),
            "review",
        ),
        BranchFact::Waiting {
            message,
            on,
            commit,
            ..
        } => (
            call(
                Verb::Wait {
                    on: on.iter().map(|key| IssueKey::from(key.as_str())).collect(),
                },
                Some(message),
                commit,
            ),
            "waiting",
        ),
        BranchFact::Landed {
            pull_request,
            message,
            commit,
            ..
        } => (call(Verb::Land { pull_request }, message, commit), "landed"),
        BranchFact::Dropped {
            message, commit, ..
        } => (call(Verb::Drop, message, commit), "dropped"),
        BranchFact::Unknown { .. } => return None,
    })
}

/// What a run last brought `issue` to, if it records it in a form this run reads.
fn brought_before(issue: &Issue) -> Option<Brought> {
    match issue.metadata.get(BROUGHT_KEY) {
        Some(MetadataValue::String(json)) => serde_json::from_str(json).ok(),
        _ => None,
    }
}

/// Writes what `step` asks of the issue of `branch`, at `now`.
fn apply(
    multica: &Multica,
    reads: &mut Reads<'_>,
    branch: &str,
    step: Step,
    now: Timestamp,
) -> Result<Did, WorkError> {
    let bringing = match step {
        Step::Bring(bringing) => bringing,
        Step::Unknown => return Ok(Did::Unknown),
        Step::Untracked => return Ok(Did::Untracked),
        Step::Failed(error) => return Ok(Did::Failed(error)),
    };
    let moving_back = bringing.moves_back();
    let Bringing {
        issue,
        call,
        state,
        change,
        before,
    } = *bringing;
    let moved_back = if moving_back
        && let Some(before) = &before
        && let Some(wanted) = call.verb.wanted()
    {
        multica.comment_once(
            &issue.id,
            None,
            &moved_back_note(&issue.status, &wanted, state),
            &moved_back_key(&issue, before),
        )?;
        Some(issue.status.clone())
    } else {
        None
    };
    let id = issue.id.clone();
    let worked = work::on_issue(
        multica,
        reads,
        &call,
        issue,
        branch,
        before.as_ref().and_then(|before| before.comment.as_deref()),
        now,
    )?;
    // A call with nothing to say leaves no comment, and the one left for this state before stays the
    // last one left.
    let comment = worked.comment.clone().or_else(|| {
        before
            .as_ref()
            .filter(|before| before.state == state)
            .and_then(|before| before.comment.clone())
    });
    let now_brought = Brought {
        state: state.to_owned(),
        comment,
        at: now,
    };
    let moved = matches!(change, Change::Moved { .. });
    let same = before.as_ref().is_some_and(|before| {
        before.state == now_brought.state && before.comment == now_brought.comment
    });
    if !matches!(worked.change, Change::Left { .. }) && (moved || !same) {
        let json = serde_json::to_string(&now_brought).expect("what a run brought is plain data");
        multica.set_metadata(&id, BROUGHT_KEY, &json)?;
    }
    Ok(Did::Brought {
        worked: Box::new(worked),
        moved_back,
    })
}

/// The comment on an issue someone moved to `from` by hand, which a run moves back to `to` because
/// the repository answered `state` for its branch. It reports work, so sessions reading new comments
/// pass over it.
fn moved_back_note(from: &StatusKey, to: &StatusKey, state: &str) -> String {
    let mut note = issue_comment::opening("git의 사실대로 status를 되돌렸습니다.", &[]);
    let _ = write!(
        note,
        "보드에서 `{from}`로 옮긴 이슈를, 저장소가 이 브랜치를 `{state}`로 답해 `{to}`로 다시 옮깁니다. 다르게 두려면 git의 사실을 바꿔 주세요.\n\n"
    );
    note.push_str(&marker::block(work::KIND, "version=0"));
    note
}

/// The idempotency key of the note on `issue` that moves it back from where someone moved it after
/// the run brought it to `before`: one note for each such move.
fn moved_back_key(issue: &Issue, before: &Brought) -> String {
    let material = format!(
        "{}\n{}\n{}\n{}",
        issue.id.as_ref(),
        before.state,
        issue.status,
        before.at
    );
    format!("steprail-branches-{}", sha256::hex(material.as_bytes()))
}

impl Kept {
    /// How many branches' issues could not be brought, or would not be.
    pub(crate) fn failed(&self) -> usize {
        match self {
            Self::Busy => 0,
            Self::Planned(steps) => steps
                .iter()
                .filter(|(_, step)| matches!(step, Step::Failed(_)))
                .count(),
            Self::Written(did) => did
                .iter()
                .filter(|(_, did)| matches!(did, Did::Failed(_)))
                .count(),
        }
    }
}

/// As `steprail branches` prints it: one line for each branch it was answered about.
impl fmt::Display for Kept {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Busy => writeln!(
                f,
                "Another `steprail branches` is running in this checkout; nothing was written."
            ),
            _ if self.is_empty() => {
                writeln!(
                    f,
                    "No unfinished issue of this repository records a branch."
                )
            }
            Self::Planned(steps) => {
                writeln!(f, "Nothing was written (--dry-run):")?;
                steps
                    .iter()
                    .try_for_each(|(branch, step)| writeln!(f, "`{branch}`: {}", Planning(step)))
            }
            Self::Written(did) => did
                .iter()
                .try_for_each(|(branch, did)| writeln!(f, "`{branch}`: {did}")),
        }
    }
}

impl Kept {
    fn is_empty(&self) -> bool {
        match self {
            Self::Busy => false,
            Self::Planned(steps) => steps.is_empty(),
            Self::Written(did) => did.is_empty(),
        }
    }
}

/// A step as a dry run says it.
struct Planning<'a>(&'a Step);

impl fmt::Display for Planning<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let step = self.0;
        match step {
            Step::Bring(bringing) => {
                let Bringing { issue, change, .. } = bringing.as_ref();
                let key = &issue.key;
                match change {
                    Change::Moved { from } => write!(
                        f,
                        "would move {key} from `{from}` to `{}`",
                        step_wanted(step).map_or_else(String::new, |wanted| wanted.to_string())
                    )?,
                    Change::Created | Change::Unchanged => {
                        write!(f, "{key} stays in `{}`", issue.status)?;
                    }
                    Change::Left { left, .. } => f.write_str(left.told(key).trim_start())?,
                }
                if bringing.moves_back() {
                    f.write_str(", back from where someone moved it, saying so on the issue")?;
                }
                if !matches!(change, Change::Left { .. }) {
                    f.write_str(".")?;
                }
                Ok(())
            }
            Step::Unknown => f.write_str("the repository cannot tell; nothing would be written."),
            Step::Untracked => f.write_str(
                "no unfinished issue of this repository records it; nothing would be written.",
            ),
            Step::Failed(error) => write!(f, "failed: {error}"),
        }
    }
}

/// The status `step` would bring its issue to.
fn step_wanted(step: &Step) -> Option<StatusKey> {
    match step {
        Step::Bring(bringing) => bringing.call.verb.wanted(),
        Step::Unknown | Step::Untracked | Step::Failed(_) => None,
    }
}

impl fmt::Display for Did {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Brought { worked, moved_back } => {
                if let Some(from) = moved_back {
                    write!(f, "{} had been moved to `{from}` by hand; ", worked.key)?;
                }
                write!(f, "{worked}")
            }
            Self::Unknown => f.write_str("the repository cannot tell; nothing was written."),
            Self::Untracked => f.write_str(
                "no unfinished issue of this repository records it; nothing was written.",
            ),
            Self::Failed(error) => write!(f, "failed: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use jiff::SignedDuration;
    use serde_json::json;

    use super::*;
    use crate::work::tests::{BRANCH, Board, git, now};

    /// Declares on the remote's `main` a branches command that keeps the branches it is given in
    /// `given` and prints `facts`, which each test writes.
    fn declared(board: &Board) {
        let root = board.root.path().display();
        let contract = format!(
            "version = 0\n\n[branches]\nrun = \"cat > '{root}/given'; cat '{root}/facts'\"\n"
        );
        git(&board.work, &["switch", "--quiet", "main"]);
        fs::write(board.work.join(RepoContract::FILE), contract).unwrap();
        git(&board.work, &["add", "--all"]);
        git(
            &board.work,
            &[
                "-c",
                "user.name=Someone",
                "-c",
                "user.email=someone@example.com",
                "commit",
                "--quiet",
                "--message",
                "branches",
            ],
        );
        git(&board.work, &["push", "--quiet", "origin", "main"]);
        git(&board.work, &["switch", "--quiet", BRANCH]);
    }

    /// Has the branches command print `facts`, in the format's version.
    fn facts(board: &Board, facts: &serde_json::Value) {
        let printed = json!({"version": BranchFacts::VERSION, "branches": facts});
        fs::write(board.root.path().join("facts"), printed.to_string()).unwrap();
    }

    /// A run, `minutes` after the tests' time.
    fn kept(board: &Board, dry_run: bool, minutes: i64) -> Result<Kept, BranchesError> {
        let asked = Asked {
            project: None,
            dry_run,
        };
        let at = now()
            .checked_add(SignedDuration::from_mins(minutes))
            .unwrap();
        run(&board.git, &board.multica, &asked, at)
    }

    fn comments(board: &Board, number: u32) -> Vec<String> {
        (1..)
            .map_while(|n| board.read(number, &format!("comment-{n}")))
            .collect()
    }

    #[test]
    fn a_run_brings_each_branch_s_issue_where_the_repository_says_its_work_stands_once() {
        let board = Board::new();
        declared(&board);
        board.issue(7, "in_progress", Some(BRANCH));
        board.issue(8, "todo", Some("feature/reset"));
        board.issue(9, "blocked", Some("feature/spike"));
        board.issue(10, "in_review", Some("feature/audit"));
        facts(
            &board,
            &json!([
                {"state": "review", "branch": BRANCH, "round": 1, "pull_request": "https://example.com/pr/12"},
                {"state": "working", "branch": "feature/reset"},
                {"state": "unknown", "branch": "feature/spike"},
                {"state": "landed", "branch": "feature/audit", "commit": "4b1c2e9"},
                {"state": "dropped", "branch": "feature/gone"}
            ]),
        );

        assert_eq!(
            kept(&board, true, 0).unwrap().to_string(),
            "Nothing was written (--dry-run):\n\
             `feature/sign-in`: would move APP-7 from `in_progress` to `in_review`.\n\
             `feature/reset`: would move APP-8 from `todo` to `in_progress`.\n\
             `feature/spike`: the repository cannot tell; nothing would be written.\n\
             `feature/audit`: would move APP-10 from `in_review` to `done`.\n\
             `feature/gone`: no unfinished issue of this repository records it; nothing would be written.\n"
        );
        assert_eq!(board.writes(), "");
        assert_eq!(
            fs::read_to_string(board.root.path().join("given")).unwrap(),
            "feature/audit\nfeature/reset\nfeature/sign-in\nfeature/spike\n"
        );

        kept(&board, false, 0).unwrap();
        assert_eq!(
            [7, 8, 9, 10].map(|number| board.read(number, "status").unwrap()),
            ["in_review", "in_progress", "blocked", "done"]
        );
        assert!(
            comments(&board, 7)
                .concat()
                .contains("풀 리퀘스트: https://example.com/pr/12"),
            "{:?}",
            comments(&board, 7)
        );

        let (written, asked) = (
            board.writes(),
            board.calls().matches("issue comment").count(),
        );
        kept(&board, false, 5).unwrap();
        assert_eq!(
            (
                board.writes(),
                board.calls().matches("issue comment").count()
            ),
            (written, asked)
        );
    }

    #[test]
    fn a_status_moved_by_hand_is_moved_back_with_a_note_and_one_the_repository_cannot_tell_stays() {
        let board = Board::new();
        declared(&board);
        board.issue(7, "in_progress", Some(BRANCH));
        board.issue(9, "in_progress", Some("feature/spike"));
        facts(
            &board,
            &json!([
                {"state": "review", "branch": BRANCH, "round": 2},
                {"state": "unknown", "branch": "feature/spike"}
            ]),
        );
        kept(&board, false, 0).unwrap();
        assert_eq!(comments(&board, 7).len(), 1);

        fs::write(
            board.root.path().join("issues/issue-7/status"),
            "in_progress",
        )
        .unwrap();
        fs::write(board.root.path().join("issues/issue-9/status"), "blocked").unwrap();
        let said = kept(&board, false, 5).unwrap().to_string();
        assert!(
            said.contains("`feature/sign-in`: APP-7 had been moved to `in_progress` by hand; Moved APP-7 from `in_progress` to `in_review`."),
            "{said}"
        );
        assert_eq!(
            [7, 9].map(|number| board.read(number, "status").unwrap()),
            ["in_review", "blocked"]
        );
        let notes = comments(&board, 7);
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(
            notes[1].starts_with("git의 사실대로 status를 되돌렸습니다."),
            "{notes:?}"
        );

        let written = board.writes();
        kept(&board, false, 10).unwrap();
        assert_eq!(board.writes(), written);

        fs::write(
            board.root.path().join("issues/issue-7/status"),
            "in_progress",
        )
        .unwrap();
        kept(&board, false, 15).unwrap();
        assert_eq!(comments(&board, 7).len(), 3);
    }

    #[test]
    fn a_run_writes_nothing_when_the_command_leaves_a_branch_it_was_given_unanswered() {
        let board = Board::new();
        declared(&board);
        board.issue(7, "in_progress", Some(BRANCH));
        board.issue(8, "todo", Some("feature/reset"));
        facts(&board, &json!([{"state": "review", "branch": BRANCH}]));

        let error = kept(&board, false, 0).unwrap_err().to_string();
        assert!(
            error.ends_with("`feature/reset` was given but is not answered"),
            "{error}"
        );
        assert_eq!(board.writes(), "");
    }
}
