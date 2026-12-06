//! `steprail-smoke`, the smoke test a team runs against its Multica deployment before relying on
//! an upgrade. It checks the server behaviours approvals and the step tools rely on, without an
//! agent CLI, whose model does not run a command the same way each time. Outside a run it is the
//! operator's check, signed in as them; in a run it is the probe the daemon starts for the check's
//! issue, acting with the run token.

use std::ffi::OsString;
use std::io;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use clap::Parser;
use steprail_multica::{
    Actor, AgentId, Comment, Issue, IssueId, IssueKey, IssueScope, Multica, MulticaError,
    NewAssignee, NewIssue, RunContext, RunStart, RunState, StatusCatalog, StatusKey, TimelineEntry,
    User,
};
use steprail_process::Termination;

use crate::approval::{self, Unapproved};
use crate::plan_revision::{self, Draft, Requirements};
use crate::writer::Writer;

/// How long the check waits for the probe's run to end.
const WAIT: Duration = Duration::from_secs(600);
/// How often it looks.
const POLL: Duration = Duration::from_secs(3);
/// How long the probe waits before editing its comment. Multica keeps times to the second, so an
/// edit is told apart from the post only in a later second.
const EDIT_AFTER: Duration = Duration::from_millis(1_100);
const TITLE: &str = "Steprail 스모크 시험";
const DESCRIPTION: &str =
    "`steprail-smoke`가 Multica의 동작을 확인하려고 만든 이슈입니다. 확인이 끝나면 취소됩니다.";
const PROBE_PLAN: &str = "스모크 시험의 탐침이 남긴 플랜입니다.";
const PROBE_EDIT: &str = "탐침이 이 댓글을 고쳤습니다.";
const RELATED_TITLE: &str = "Steprail 스모크 시험의 관련 이슈";
const FINISHED_TITLE: &str = "Steprail 스모크 시험의 끝난 이슈";
const PROBE_RELATED: &str = "스모크 시험의 탐침이 실행 토큰으로 이 이슈에 남긴 댓글입니다.";

/// The operator's check of a Multica deployment.
#[derive(Debug, Parser)]
#[command(
    name = "steprail-smoke",
    about = "Checks that a Multica deployment behaves as Steprail's approvals and step tools rely on"
)]
struct Arguments {
    /// The project to create the check's issue in, by its id. It needs no repository.
    #[arg(long)]
    project: String,
    /// The agent whose runtime profile names `steprail-smoke`, by its id.
    #[arg(long)]
    agent: String,
}

/// Why the check or the probe stopped before it could judge.
#[derive(Debug, thiserror::Error)]
enum SmokeError {
    #[error(transparent)]
    Multica(#[from] MulticaError),
    #[error("the probe's run has no issue")]
    RunWithoutIssue,
    #[error("the probe found no unfinished issue \"{RELATED_TITLE}\" naming {key} in its project")]
    NoRelated { key: IssueKey },
    #[error(
        "no run of the agent on issue {issue} ended within {} minutes; is its runtime online, and may you invoke the agent?",
        WAIT.as_secs() / 60
    )]
    NoRun { issue: IssueId },
    #[error("stopped by signal {signal} before the probe's run ended")]
    Stopped { signal: i32 },
}

/// One thing the check judged, and what it saw when it did not hold.
#[derive(Debug, PartialEq, Eq)]
struct Checked {
    what: &'static str,
    failure: Option<String>,
}

/// Runs `steprail-smoke` with the arguments after its name.
pub(crate) fn main(args: Vec<OsString>) -> ExitCode {
    if args.iter().any(|arg| arg == "--version") {
        println!("steprail-smoke {}", env!("CARGO_PKG_VERSION"));
        return ExitCode::SUCCESS;
    }
    match RunContext::from_env() {
        Err(missing) => {
            eprintln!("steprail-smoke: {missing}");
            ExitCode::FAILURE
        }
        Ok(Some(run)) => match steprail_process::end_commands_on_termination() {
            Ok(()) => probe(&Multica::from_env(), &run),
            Err(error) => uncaught(&error),
        },
        Ok(None) => {
            let arguments = Arguments::parse_from(
                std::iter::once(OsString::from("steprail-smoke")).chain(args),
            );
            match steprail_process::defer_termination() {
                Ok(termination) => check(
                    &Multica::from_env(),
                    &AgentId::from(arguments.agent.as_str()),
                    &arguments.project,
                    &termination,
                ),
                Err(error) => uncaught(&error),
            }
        }
    }
}

fn uncaught(error: &io::Error) -> ExitCode {
    eprintln!("steprail-smoke: cannot catch the signals that end it: {error}");
    ExitCode::FAILURE
}

/// The probe: posts a plan revision with the run token and edits it a second later, comments on
/// the related issue it finds among the project's unfinished ones and makes its issue wait on it,
/// and parks its issue in backlog, then tells the daemon the run completed, in the `claude`
/// protocol's terms.
fn probe(multica: &Multica, run: &RunContext) -> ExitCode {
    std::thread::spawn(|| std::io::copy(&mut std::io::stdin(), &mut std::io::sink()));
    let acted = act(multica, run);
    let result = serde_json::json!({
        "type": "result",
        "subtype": if acted.is_ok() { "success" } else { "error" },
        "is_error": acted.is_err(),
        "result": acted.as_ref().map_or_else(ToString::to_string, |()| String::new()),
    });
    println!("{result}");
    match acted {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("steprail-smoke: {error}");
            ExitCode::FAILURE
        }
    }
}

fn act(multica: &Multica, run: &RunContext) -> Result<(), SmokeError> {
    let run_issue = multica.run_issue(run)?.ok_or(SmokeError::RunWithoutIssue)?;
    let issue = multica.issue(run_issue.issue.as_ref())?;
    let content = plan_revision::render(
        &Draft {
            key: &issue.key,
            number: 1,
            requirements: &Requirements::of(&issue.description),
            sources: None,
            plan: PROBE_PLAN,
            related: &[],
            approval: None,
        },
        None,
    );
    let posted = multica.comment(&issue.id, run_issue.trigger_comment.as_ref(), &content)?;
    std::thread::sleep(EDIT_AFTER);
    multica.update_comment(&posted, &format!("{content}\n{PROBE_EDIT}\n"))?;
    let related = related_to(multica, &issue)?;
    multica.comment(&related.id, None, PROBE_RELATED)?;
    multica.add_blocker(&issue.id, &related.key)?;
    multica.set_status(&issue.id, &StatusKey::backlog(), RunStart::Allowed)?;
    Ok(())
}

/// The related issue the operator made for `issue`, found as the step tools find the work in
/// flight: among its project's unfinished issues.
fn related_to(multica: &Multica, issue: &Issue) -> Result<Issue, SmokeError> {
    let missing = || SmokeError::NoRelated {
        key: issue.key.clone(),
    };
    let project = issue.project.as_ref().ok_or_else(missing)?;
    multica
        .issues(
            IssueScope::Project(project),
            &multica.status_catalog()?.unfinished(),
        )?
        .into_iter()
        .find(|other| {
            other.title == RELATED_TITLE && other.description.contains(issue.key.as_ref())
        })
        .ok_or_else(missing)
}

/// The operator's check: creates an issue for the agent in backlog, a related issue and a cancelled
/// one beside it, and moves the first out of backlog, which starts the probe's run. Then it moves
/// that issue out of backlog again and judges what Multica recorded. Every issue it made is
/// cancelled at the end, whatever was found and when a signal stops it first: the check's first,
/// since cancelling the related issue it waits on would wake its agent.
fn check(multica: &Multica, agent: &AgentId, project: &str, termination: &Termination) -> ExitCode {
    let observed = match observe(multica, agent, project, termination) {
        Ok(observed) => observed,
        Err(error) => {
            eprintln!("steprail-smoke: {error}");
            return ExitCode::FAILURE;
        }
    };
    match observed.judged {
        Ok(mut checked) => {
            checked.push(observed.cancelled);
            println!("steprail-smoke: checked on {}", observed.key);
            for check in &checked {
                print(check);
            }
            if checked.iter().all(|check| check.failure.is_none()) {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(error) => {
            eprintln!("steprail-smoke: checking on {}: {error}", observed.key);
            print(&observed.cancelled);
            match error {
                SmokeError::Stopped { signal } => {
                    u8::try_from(128 + signal).map_or(ExitCode::FAILURE, ExitCode::from)
                }
                _ => ExitCode::FAILURE,
            }
        }
    }
}

fn print(check: &Checked) {
    match &check.failure {
        None => println!("ok    {}", check.what),
        Some(failure) => println!("FAIL  {}: {failure}", check.what),
    }
}

/// What the check judged on the issue it made, or why it could not, and whether it cancelled the
/// issues it made.
struct Observed {
    key: IssueKey,
    judged: Result<Vec<Checked>, SmokeError>,
    cancelled: Checked,
}

fn observe(
    multica: &Multica,
    agent: &AgentId,
    project: &str,
    termination: &Termination,
) -> Result<Observed, SmokeError> {
    let me = multica.signed_in_user()?;
    let issue = multica.create_issue(&NewIssue {
        title: TITLE,
        description: DESCRIPTION,
        project,
        parent: None,
        assignee: Some(NewAssignee::Agent(agent)),
        status: Some(&StatusKey::backlog()),
        on_pull_request_merge: None,
    })?;
    let mut beside = Vec::new();
    let judged = make_beside(multica, project, &issue, &mut beside)
        .and_then(|beside| run_and_judge(multica, agent, &me, &issue.id, &beside, termination));
    let closed: Vec<String> = [&issue.id]
        .into_iter()
        .chain(&beside)
        .filter_map(|made| {
            multica
                .set_status(made, &StatusKey::cancelled(), RunStart::Suppressed)
                .err()
                .map(|error| format!("{made}: {error}"))
        })
        .collect();
    Ok(Observed {
        key: issue.key,
        judged,
        cancelled: Checked {
            what: "the issues the check made are cancelled",
            failure: (!closed.is_empty()).then(|| closed.join("; ")),
        },
    })
}

/// The issues made beside the check's: one for the probe to relate to, and a cancelled one an
/// unfinished listing must leave out.
struct Beside {
    related: IssueId,
    finished: IssueId,
}

/// Makes them, noting in `made` each one that is not cancelled yet, so it is cancelled whatever
/// happens next.
fn make_beside(
    multica: &Multica,
    project: &str,
    issue: &Issue,
    made: &mut Vec<IssueId>,
) -> Result<Beside, SmokeError> {
    let related = multica.create_issue(&NewIssue {
        title: RELATED_TITLE,
        description: &format!(
            "{} 스모크 시험이 관련 작업으로 쓰는 이슈입니다. 확인이 끝나면 취소됩니다.",
            issue.key
        ),
        project,
        parent: None,
        assignee: None,
        status: Some(&StatusKey::backlog()),
        on_pull_request_merge: None,
    })?;
    made.push(related.id.clone());
    let finished = multica.create_issue(&NewIssue {
        title: FINISHED_TITLE,
        description: DESCRIPTION,
        project,
        parent: None,
        assignee: None,
        status: Some(&StatusKey::cancelled()),
        on_pull_request_merge: None,
    })?;
    if finished.status != StatusKey::cancelled() {
        made.push(finished.id.clone());
    }
    Ok(Beside {
        related: related.id,
        finished: finished.id,
    })
}

fn run_and_judge(
    multica: &Multica,
    agent: &AgentId,
    me: &User,
    issue: &IssueId,
    beside: &Beside,
    termination: &Termination,
) -> Result<Vec<Checked>, SmokeError> {
    stop_if_asked(termination)?;
    multica.set_status(issue, &StatusKey::todo(), RunStart::Allowed)?;
    let ended = wait_for_run(multica, agent, issue, termination)?;
    let started = Checked {
        what: "a member's move out of backlog starts the assigned agent's run, which completes",
        failure: (ended != RunState::Completed).then(|| format!("the run ended {ended:?}")),
    };
    if started.failure.is_some() {
        return Ok(vec![started]);
    }
    multica.set_status(issue, &StatusKey::todo(), RunStart::Suppressed)?;
    let timeline = multica.timeline(issue)?;
    let catalog = multica.status_catalog()?;
    let issue = multica.issue(issue.as_ref())?;
    let listed = match &issue.project {
        Some(project) => multica.issues(IssueScope::Project(project), &catalog.unfinished())?,
        None => Vec::new(),
    };
    let related_timeline = multica.timeline(&beside.related)?;
    let mut checked = vec![started];
    checked.extend(judge(&timeline, &catalog, &issue, me, agent));
    checked.extend(judge_relations(
        &listed,
        beside,
        &related_timeline,
        &issue,
        agent,
    ));
    checked.push(judge_resolving(multica, &beside.related, &related_timeline));
    Ok(checked)
}

/// The probe's comment on the related issue among `related_timeline`'s.
fn probe_comment(related_timeline: &[TimelineEntry]) -> Option<&Comment> {
    related_timeline.iter().find_map(|entry| match entry {
        TimelineEntry::Comment(comment) if comment.content.contains(PROBE_RELATED) => Some(comment),
        TimelineEntry::Comment(_) | TimelineEntry::StatusChanged(_) => None,
    })
}

/// Resolves, as the operator, the thread of the probe's comment on the related issue, which the
/// run wrote, and judges that the timeline then shows it resolved: withdrawing a scope notice that
/// someone else posted needs it.
fn judge_resolving(
    multica: &Multica,
    related: &IssueId,
    related_timeline: &[TimelineEntry],
) -> Checked {
    let failure = match probe_comment(related_timeline) {
        None => Some("the probe's comment on the related issue is not there".to_owned()),
        Some(comment) => match multica
            .resolve_comment(&comment.id)
            .and_then(|()| multica.timeline(related))
        {
            Err(error) => Some(error.to_string()),
            Ok(timeline) => match probe_comment(&timeline) {
                Some(comment) if comment.resolved => None,
                Some(_) => Some("the timeline shows its thread unresolved".to_owned()),
                None => Some("the timeline no longer holds it".to_owned()),
            },
        },
    };
    Checked {
        what: "a member resolves the thread of a comment someone else wrote",
        failure,
    }
}

/// What Multica shows of the work in flight the check made: the unfinished listing holds the
/// related issue and leaves out the cancelled one, and the probe's comment on the related issue
/// and its issue's wait on it are there.
fn judge_relations(
    listed: &[Issue],
    beside: &Beside,
    related_timeline: &[TimelineEntry],
    issue: &Issue,
    agent: &AgentId,
) -> Vec<Checked> {
    let lists = |id: &IssueId| listed.iter().any(|listed| listed.id == *id);
    let comment = probe_comment(related_timeline);
    vec![
        Checked {
            what: "a listing by several statuses holds those statuses' issues only",
            failure: match (lists(&beside.related), lists(&beside.finished)) {
                (true, false) => None,
                (related, finished) => Some(format!(
                    "the unfinished listing {} the backlog issue and {} the cancelled one",
                    if related { "held" } else { "left out" },
                    if finished { "held" } else { "left out" }
                )),
            },
        },
        Checked {
            what: "a run's comment on another issue is recorded as its agent",
            failure: match comment.map(|comment| &comment.author) {
                Some(Actor::Agent(by)) if by == agent => None,
                other => Some(format!("saw {other:?}, not the agent {agent}")),
            },
        },
        Checked {
            what: "a run makes its issue wait on another",
            failure: (!issue
                .blockers
                .iter()
                .any(|blocker| blocker.issue == beside.related && !blocker.closed))
            .then(|| format!("{} waits on {:?}", issue.key, issue.blockers)),
        },
    ]
}

/// How the newest run of `agent` on `issue` ended, unless a signal stops the wait.
fn wait_for_run(
    multica: &Multica,
    agent: &AgentId,
    issue: &IssueId,
    termination: &Termination,
) -> Result<RunState, SmokeError> {
    let deadline = Instant::now() + WAIT;
    loop {
        stop_if_asked(termination)?;
        let newest = multica
            .agent_runs(agent)?
            .into_iter()
            .find(|run| run.issue.as_ref() == Some(issue));
        match newest.map(|run| run.state) {
            Some(RunState::InFlight(_)) | None if Instant::now() < deadline => {
                std::thread::sleep(POLL);
            }
            Some(RunState::InFlight(_)) | None => {
                return Err(SmokeError::NoRun {
                    issue: issue.clone(),
                });
            }
            Some(ended) => return Ok(ended),
        }
    }
}

/// Stops the check once a signal has asked it to end, before it starts a run or while it waits on
/// one.
fn stop_if_asked(termination: &Termination) -> Result<(), SmokeError> {
    match termination.requested() {
        Some(signal) => Err(SmokeError::Stopped { signal }),
        None => Ok(()),
    }
}

/// What the timeline shows of the check: the operator moved the issue out of backlog, the probe
/// posted and edited a plan revision and parked the issue, and the operator moved it out again.
fn judge(
    timeline: &[TimelineEntry],
    catalog: &StatusCatalog,
    issue: &Issue,
    me: &User,
    agent: &AgentId,
) -> Vec<Checked> {
    let changes: Vec<_> = timeline
        .iter()
        .filter_map(|entry| match entry {
            TimelineEntry::StatusChanged(change) => Some(change),
            TimelineEntry::Comment(_) => None,
        })
        .collect();
    let first_out = changes
        .iter()
        .find(|change| change.from.is_backlog() && !change.to.is_backlog());
    let parked = changes.iter().find(|change| change.to.is_backlog());
    let mut checked = vec![
        Checked {
            what: "a member's status change is recorded as that member, with their name",
            failure: match first_out.map(|change| &change.by) {
                Some(Actor::Member {
                    user,
                    name: Some(_),
                }) if *user == me.id => None,
                other => Some(format!("saw {other:?}, not {} ({})", me.name, me.id)),
            },
        },
        Checked {
            what: "a run's status change is recorded as its agent",
            failure: match parked.map(|change| &change.by) {
                Some(Actor::Agent(by)) if by == agent => None,
                other => Some(format!("saw {other:?}, not the agent {agent}")),
            },
        },
    ];
    let revisions = match plan_revision::revisions(timeline) {
        Ok(revisions) if revisions.len() == 1 => revisions,
        Ok(revisions) => {
            checked.push(Checked {
                what: "a run's comment keeps its plan revision marker",
                failure: Some(format!("found {} plan revisions, not one", revisions.len())),
            });
            return checked;
        }
        Err(error) => {
            checked.push(Checked {
                what: "a run's comment keeps its plan revision marker",
                failure: Some(error.to_string()),
            });
            return checked;
        }
    };
    let comment = &revisions[0].comment;
    checked.extend([
        Checked {
            what: "a run's comment keeps its plan revision marker and is recorded as its agent",
            failure: match &comment.author {
                Actor::Agent(by) if by == agent => None,
                other => Some(format!("saw {other:?}, not the agent {agent}")),
            },
        },
        Checked {
            what: "an edited comment's updated_at moves past its created_at",
            failure: (comment.updated_at <= comment.created_at).then(|| {
                format!(
                    "created {} and updated {}",
                    comment.created_at, comment.updated_at
                )
            }),
        },
        Checked {
            what: "a member's move out of backlog approves a run's plan",
            failure: match approval::judge(
                timeline,
                &revisions,
                issue,
                catalog,
                Some(&Writer::Agent(agent.clone())),
                None,
            ) {
                Ok(_) => None,
                Err(unapproved) => Some(unapproved.to_string()),
            },
        },
        Checked {
            what: "the same move approves nothing in that member's own local session",
            failure: match approval::judge(
                timeline,
                &revisions,
                issue,
                catalog,
                Some(&Writer::Member(me.id.clone())),
                None,
            ) {
                Err(Unapproved::ByWriter { .. }) => None,
                other => Some(format!("judged {other:?}")),
            },
        },
    ]);
    checked
}

#[cfg(test)]
mod tests {
    use steprail_multica::{
        ActivityId, Blocker, Comment, CommentId, StatusCategory, StatusChange, UserId,
    };

    use super::*;

    fn at(second: u32) -> jiff::Timestamp {
        format!("2026-11-29T10:00:{second:02}Z").parse().unwrap()
    }

    fn operator() -> User {
        User {
            id: UserId::from("kim"),
            name: "Kim".to_owned(),
        }
    }

    fn member() -> Actor {
        Actor::Member {
            user: UserId::from("kim"),
            name: Some("Kim".to_owned()),
        }
    }

    fn moved(by: Actor, from: &str, to: &str, second: u32) -> TimelineEntry {
        TimelineEntry::StatusChanged(StatusChange {
            id: ActivityId::from(format!("move-{second}").as_str()),
            by,
            from: StatusKey::from(from),
            to: StatusKey::from(to),
            at: at(second),
        })
    }

    /// The timeline of a check that held, with `parked_by` making the probe's move.
    fn timeline(parked_by: Actor) -> Vec<TimelineEntry> {
        let agent = Actor::Agent(AgentId::from("agent-1"));
        let content = plan_revision::render(
            &Draft {
                key: &IssueKey::from("APP-12"),
                number: 1,
                requirements: &Requirements::of(DESCRIPTION),
                sources: None,
                plan: PROBE_PLAN,
                related: &[],
                approval: None,
            },
            None,
        );
        vec![
            moved(member(), "backlog", "todo", 0),
            TimelineEntry::Comment(Comment {
                id: CommentId::from("c1"),
                author: agent,
                parent: None,
                content: format!("{content}\n{PROBE_EDIT}\n"),
                created_at: at(1),
                updated_at: at(3),
                deleted: false,
                resolved: false,
                revision: None,
            }),
            moved(parked_by, "todo", "backlog", 4),
            moved(member(), "backlog", "todo", 5),
        ]
    }

    fn judged(timeline: &[TimelineEntry]) -> Vec<Checked> {
        let catalog: StatusCatalog = [
            (StatusKey::backlog(), StatusCategory::Unstarted),
            (StatusKey::todo(), StatusCategory::Unstarted),
        ]
        .into_iter()
        .collect();
        let issue = Issue {
            id: IssueId::from("issue-9"),
            key: IssueKey::from("SMK-1"),
            number: steprail_multica::IssueNumber::from(1),
            title: TITLE.to_owned(),
            description: DESCRIPTION.to_owned(),
            status: StatusKey::todo(),
            project: None,
            priority: steprail_multica::Priority::None,
            assignee: None,
            parent: None,
            stage: None,
            blockers: Vec::new(),
            dependents: None,
            last_activity_at: None,
            metadata: std::collections::BTreeMap::new(),
        };
        judge(
            timeline,
            &catalog,
            &issue,
            &operator(),
            &AgentId::from("agent-1"),
        )
    }

    #[test]
    fn a_deployment_that_records_as_steprail_relies_on_passes_every_check() {
        let checked = judged(&timeline(Actor::Agent(AgentId::from("agent-1"))));
        assert_eq!(checked.len(), 6);
        let failed: Vec<&Checked> = checked
            .iter()
            .filter(|check| check.failure.is_some())
            .collect();
        assert!(failed.is_empty(), "{failed:?}");
    }

    fn issue(id: &str, key: &str, blockers: Vec<Blocker>) -> Issue {
        Issue {
            id: IssueId::from(id),
            key: IssueKey::from(key),
            number: steprail_multica::IssueNumber::from(
                key.rsplit_once('-').unwrap().1.parse::<u32>().unwrap(),
            ),
            title: TITLE.to_owned(),
            description: DESCRIPTION.to_owned(),
            status: StatusKey::todo(),
            project: None,
            priority: steprail_multica::Priority::None,
            assignee: None,
            parent: None,
            stage: None,
            blockers,
            dependents: None,
            last_activity_at: None,
            metadata: std::collections::BTreeMap::new(),
        }
    }

    #[test]
    fn the_work_in_flight_checks_hold_only_when_multica_records_the_probe_s_relations() {
        let beside = Beside {
            related: IssueId::from("issue-10"),
            finished: IssueId::from("issue-11"),
        };
        let waiting = issue(
            "issue-9",
            "SMK-1",
            vec![Blocker {
                issue: IssueId::from("issue-10"),
                key: IssueKey::from("SMK-2"),
                title: RELATED_TITLE.to_owned(),
                closed: false,
                by_stage: false,
            }],
        );
        let commented = |by: Actor| {
            vec![TimelineEntry::Comment(Comment {
                id: CommentId::from("c2"),
                author: by,
                parent: None,
                content: PROBE_RELATED.to_owned(),
                created_at: at(2),
                updated_at: at(2),
                deleted: false,
                resolved: false,
                revision: None,
            })]
        };
        let agent = AgentId::from("agent-1");
        let held = judge_relations(
            &[issue("issue-10", "SMK-2", Vec::new())],
            &beside,
            &commented(Actor::Agent(agent.clone())),
            &waiting,
            &agent,
        );
        assert!(held.iter().all(|check| check.failure.is_none()), "{held:?}");

        let failed: Vec<&str> = judge_relations(
            &[
                issue("issue-10", "SMK-2", Vec::new()),
                issue("issue-11", "SMK-3", Vec::new()),
            ],
            &beside,
            &commented(member()),
            &issue("issue-9", "SMK-1", Vec::new()),
            &agent,
        )
        .iter()
        .filter(|check| check.failure.is_some())
        .map(|check| check.what)
        .collect();
        assert_eq!(
            failed,
            [
                "a listing by several statuses holds those statuses' issues only",
                "a run's comment on another issue is recorded as its agent",
                "a run makes its issue wait on another",
            ]
        );
    }

    #[test]
    fn a_run_s_move_recorded_as_a_member_fails_the_checks_that_rest_on_it() {
        let failed: Vec<&str> = judged(&timeline(member()))
            .iter()
            .filter(|check| check.failure.is_some())
            .map(|check| check.what)
            .collect();
        assert_eq!(failed, ["a run's status change is recorded as its agent"]);
    }
}
