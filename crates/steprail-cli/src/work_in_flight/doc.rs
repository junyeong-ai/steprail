//! The work in flight of a workspace as a Multica doc, for the people who follow the work: what
//! waits on someone first, then the unfinished issues by project, all in tables, since Multica's
//! mobile app shows a Mermaid block as code. It ends with a marker the next write reads: the digest
//! of what it says, so a gathering that found nothing new writes nothing, and the proof that
//! Steprail wrote it, so a doc a person wrote is never replaced.

use std::fmt::Write as _;

use jiff::Timestamp;
use jiff::tz::TimeZone;
use steprail_multica::{
    Blocker, DocId, Issue, IssueRun, Multica, MulticaError, Project, RunState, User, Visibility,
};

use super::SHOWN;
use super::workspace::{
    self, ApprovalState, Detail, Grouping, LatestRevision, Listed, Runs, Scope, Tracked,
    WorkspaceWork,
};
use crate::approval::Unapproved;
use crate::planned_scopes::Planned;
use crate::pull_request::Review;
use crate::snapshot::{self, Published, ScopesFrom};
use crate::{marker, sha256};

/// How many of an issue's scopes its row names.
const PUBLISHED_SCOPES: usize = 3;

/// The title of a doc this writes.
const TITLE: &str = "진행 중인 작업";
/// The kind of the marker that ends a doc this writes.
const KIND: &str = "work-in-flight";
/// The version of that marker's form.
const VERSION: u32 = 0;

/// Where a gathering is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    /// A doc made for it.
    New,
    /// A doc an earlier write made.
    Existing(DocId),
}

/// What writing did, to which doc.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Written {
    Created(DocId),
    Updated(DocId),
    /// The doc already said the same.
    Unchanged(DocId),
}

/// Why a gathering was not written.
#[derive(Debug, thiserror::Error)]
pub(crate) enum DocError {
    #[error(transparent)]
    Multica(#[from] MulticaError),
    #[error(
        "a doc is read by every member of the workspace, so it does not show the projects gathered across the whole workspace; name the projects to show"
    )]
    WholeWorkspace,
    #[error(
        "project `{0}` is not visible to the whole workspace, so a doc everyone reads does not show it"
    )]
    NotShared(String),
    #[error(
        "doc `{0}` does not end with the marker Steprail writes, so it is not replaced; it may be a doc a person wrote"
    )]
    NotWritten(DocId),
}

/// Gathers the work in flight of `scope` and writes it to `target`, when `scope` names projects
/// the whole workspace can see. A doc is read by every member of the workspace, so it shows no project
/// that only some of them can.
pub(crate) fn write(
    multica: &Multica,
    scope: Scope,
    target: &Target,
    zone: &TimeZone,
) -> Result<Written, DocError> {
    let Scope::Projects(projects) = &scope else {
        return Err(DocError::WholeWorkspace);
    };
    if let Some(project) = projects
        .iter()
        .find(|project| project.visibility != Visibility::Workspace)
    {
        return Err(DocError::NotShared(project.title.clone()));
    }
    let viewer = multica.signed_in_user()?;
    let work = workspace::gather(multica, scope)?;
    let body = body(&work, &viewer, zone);
    let digest = sha256::hex(body.as_bytes());
    let content = format!(
        "{}{body}\n{}",
        heading(&work, zone),
        marker::block(KIND, &format!("version={VERSION} digest={digest}"))
    );
    match target {
        Target::New => Ok(Written::Created(multica.create_doc(TITLE, &content)?.id)),
        Target::Existing(id) => {
            let doc = multica.doc(id)?;
            match digest_in(&doc.content) {
                None => Err(DocError::NotWritten(id.clone())),
                Some(written) if written == digest => Ok(Written::Unchanged(id.clone())),
                Some(_) => {
                    multica.update_doc(id, doc.revision, &content)?;
                    Ok(Written::Updated(id.clone()))
                }
            }
        }
    }
}

/// `work` as the Markdown a doc holds, without the marker, for `viewer`, who gathered it, with its
/// times in `zone`.
pub(crate) fn render(work: &WorkspaceWork, viewer: &User, zone: &TimeZone) -> String {
    heading(work, zone) + &body(work, viewer, zone)
}

/// The title and when the work was gathered: the part of a doc that changes at every gathering.
fn heading(work: &WorkspaceWork, zone: &TimeZone) -> String {
    format!("# {TITLE}\n\n- 모은 때: {}\n", local(work.at, zone))
}

/// What the doc says of the work: the counts and whose view it is, what waits on someone, and the
/// unfinished issues by project.
fn body(work: &WorkspaceWork, viewer: &User, zone: &TimeZone) -> String {
    let time = |at: Timestamp| local(at, zone);
    let unapproved = work.unapproved();
    let stopped = work.stopped();
    let mut body = String::new();
    let _ = writeln!(
        body,
        "- 승인되지 않은 플랜 {}건, 멈춘 실행 {}건. 진행 중인 이슈는 모두 {}건입니다.",
        unapproved.len(),
        stopped.len(),
        work.issues().count()
    );
    if work.unread > 0 {
        let _ = writeln!(
            body,
            "- 최근 활동이 늦은 이슈 {}건은 플랜과 실행을 읽지 않았습니다.",
            work.unread
        );
    }
    let unreadable = work.unreadable();
    if unreadable > 0 {
        let _ = writeln!(
            body,
            "- 이슈 {unreadable}건은 플랜이나 실행을 읽지 못했습니다. 표에 \"읽을 수 없음\"으로 보입니다."
        );
    }
    let _ = writeln!(
        body,
        "- 모은 사람: {}. 이 사람이 볼 수 있는 이슈만 담습니다.",
        cell(&viewer.name)
    );
    if let Scope::Projects(projects) = &work.scope {
        let titles: Vec<String> = projects
            .iter()
            .map(|project| cell(&project.title))
            .collect();
        let _ = writeln!(body, "- 프로젝트: {}", titles.join(", "));
    }
    body.push_str("- 승인은 각 이슈의 타임라인에 있습니다. 이 문서는 모은 때의 사본입니다.\n");
    let _ = writeln!(
        body,
        "- 시각은 모두 UTC{} 기준입니다.",
        work.at.to_zoned_datetime(zone.clone()).strftime("%:z")
    );
    waiting(&mut body, work, &unapproved, &stopped, &time);
    by_project(&mut body, work, &time);
    body
}

/// The plans not approved, the runs that stopped and the issues waiting on others, each in a
/// table when there are any.
fn waiting(
    body: &mut String,
    work: &WorkspaceWork,
    unapproved: &[Listed<'_, (u32, &Unapproved)>],
    stopped: &[Listed<'_, &IssueRun>],
    time: &impl Fn(Timestamp) -> String,
) {
    table(
        body,
        "승인되지 않은 플랜",
        &["이슈", "프로젝트", "리비전", "까닭"],
        unapproved,
        |entry| {
            let (number, reason) = entry.fact;
            vec![
                issue_cell(&entry.tracked.issue),
                group_cell(&entry.group.grouping),
                number.to_string(),
                cell(&reason.in_korean()),
            ]
        },
    );
    table(
        body,
        "멈춘 실행",
        &["이슈", "프로젝트", "담당", "마지막 실행"],
        stopped,
        |entry| {
            vec![
                issue_cell(&entry.tracked.issue),
                group_cell(&entry.group.grouping),
                assignee_cell(entry.tracked),
                run_cell(entry.fact, time),
            ]
        },
    );
    table(
        body,
        "다른 이슈를 기다리는 이슈",
        &["이슈", "프로젝트", "기다리는 이슈"],
        &work.blocked(),
        |entry| {
            let waits: Vec<String> = entry
                .fact
                .iter()
                .map(|blocker| blocker_cell(blocker, work.holds(&blocker.issue)))
                .collect();
            vec![
                issue_cell(&entry.tracked.issue),
                group_cell(&entry.group.grouping),
                waits.join("<br>"),
            ]
        },
    );
}

/// A table of the unfinished issues of each project, and a line for each project named that has
/// none.
fn by_project(body: &mut String, work: &WorkspaceWork, time: &impl Fn(Timestamp) -> String) {
    body.push_str("\n## 프로젝트별 진행 중인 이슈\n");
    let empty: Vec<&Project> = match &work.scope {
        Scope::Projects(projects) => projects
            .iter()
            .filter(|project| {
                !work.groups.iter().any(|group| {
                    matches!(&group.grouping, Grouping::Project(held) if held.id == project.id)
                })
            })
            .collect(),
        Scope::Workspace => Vec::new(),
    };
    for group in &work.groups {
        let _ = writeln!(body, "\n### {}\n", group_cell(&group.grouping));
        rows(
            body,
            &[
                "이슈",
                "status",
                "담당",
                "마지막 활동",
                "플랜",
                "마지막 실행",
                "리뷰",
                "게시",
            ],
            &group.issues,
            |tracked| {
                vec![
                    issue_cell(&tracked.issue),
                    format!("`{}`", tracked.issue.status),
                    assignee_cell(tracked),
                    tracked
                        .issue
                        .last_activity_at
                        .map_or_else(String::new, time),
                    plan_cell(tracked),
                    runs_cell(tracked, time),
                    review_cell(tracked),
                    published_cell(tracked, work.at),
                ]
            },
        );
    }
    for project in empty {
        let _ = writeln!(
            body,
            "\n### {}\n\n진행 중인 이슈가 없습니다.",
            cell(&project.title)
        );
    }
}

/// `at` in `zone`, to the minute; the zone's offset is said once, at the top.
fn local(at: Timestamp, zone: &TimeZone) -> String {
    at.to_zoned_datetime(zone.clone())
        .strftime("%Y-%m-%d %H:%M")
        .to_string()
}

/// The digest the marker at the end of `content` records, when it ends with one.
fn digest_in(content: &str) -> Option<&str> {
    let lines: Vec<&str> = content.trim_end().lines().collect();
    let last = marker::find(&lines, KIND).pop()?;
    (last.closed && last.opening + 3 == lines.len())
        .then(|| marker::field(last.fields, "digest"))
        .flatten()
}

/// A titled table of `entries`, or nothing when there are none.
fn table<T>(
    body: &mut String,
    title: &str,
    columns: &[&str],
    entries: &[Listed<'_, T>],
    row: impl Fn(&Listed<'_, T>) -> Vec<String>,
) {
    if entries.is_empty() {
        return;
    }
    let _ = writeln!(body, "\n## {title}\n");
    rows(body, columns, entries, row);
}

/// A table of `entries`, up to [`SHOWN`] rows, and how many more there are.
fn rows<T>(body: &mut String, columns: &[&str], entries: &[T], row: impl Fn(&T) -> Vec<String>) {
    let _ = writeln!(body, "| {} |", columns.join(" | "));
    let _ = writeln!(body, "|{}", " --- |".repeat(columns.len()));
    for entry in entries.iter().take(SHOWN) {
        let _ = writeln!(body, "| {} |", row(entry).join(" | "));
    }
    if entries.len() > SHOWN {
        let _ = writeln!(body, "\n외 {}건", entries.len() - SHOWN);
    }
}

/// `text` as it stands in a table cell.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace(['\r', '\n'], " ")
}

fn issue_cell(issue: &Issue) -> String {
    format!(
        "[{}](mention://issue/{}) {}",
        issue.key,
        issue.id,
        cell(&issue.title)
    )
}

/// A blocker by its key, with its title only when it is one of the issues gathered: one gathered
/// from elsewhere may sit in a project that not everyone reading can see, and Multica does not
/// say whether it does.
fn blocker_cell(blocker: &Blocker, gathered: bool) -> String {
    let mut text = format!("[{}](mention://issue/{})", blocker.key, blocker.issue);
    if gathered {
        let _ = write!(text, " {}", cell(&blocker.title));
    } else {
        text.push_str(" (여기 모으지 않은 이슈)");
    }
    if blocker.by_stage {
        text.push_str(" (앞 단계)");
    }
    text
}

fn group_cell(grouping: &Grouping) -> String {
    match grouping {
        Grouping::Project(project) => cell(&project.title),
        Grouping::Unlisted(id) => format!("목록에 없는 프로젝트 `{id}`"),
        Grouping::NoProject => "프로젝트 없음".to_owned(),
    }
}

fn assignee_cell(tracked: &Tracked) -> String {
    tracked
        .assignee
        .as_deref()
        .map_or_else(|| "없음".to_owned(), cell)
}

fn plan_cell(tracked: &Tracked) -> String {
    match &tracked.detail {
        Detail::Unread => "읽지 않음".to_owned(),
        Detail::Read { revision, .. } => match revision {
            LatestRevision::None => "없음".to_owned(),
            LatestRevision::Unreadable(_) => "읽을 수 없음".to_owned(),
            LatestRevision::Posted {
                number,
                approval,
                related,
            } => {
                let mut text = match approval {
                    ApprovalState::NotNeeded => format!("리비전 {number}"),
                    ApprovalState::Approved(approved) => {
                        format!("리비전 {number}, 승인한 사람 {}", cell(approved.by()))
                    }
                    ApprovalState::Unapproved(_) => format!("리비전 {number}, 승인되지 않음"),
                };
                for named in related {
                    let _ = write!(text, "<br>{} {}", named.relation.label(), named.key);
                }
                text
            }
        },
    }
}

/// What the issue published at `at`: its checkout's scopes while the snapshot holds, or that it
/// expired, and the scopes it plans. When the snapshot holds until is left out, since a doc
/// rewritten at each renewal would pile up revisions.
fn published_cell(tracked: &Tracked, at: Timestamp) -> String {
    let planned = match Planned::of(&tracked.issue) {
        Planned::None => String::new(),
        Planned::Unreadable(_) => "예정: 읽을 수 없음".to_owned(),
        Planned::Declared(planned) => format!("예정: {}", first_scopes(planned.scopes.keys())),
    };
    let snapshot = snapshot_text(tracked, at);
    match (snapshot.is_empty(), planned.is_empty()) {
        (false, false) => format!("{snapshot}<br>{planned}"),
        (true, _) => planned,
        (false, true) => snapshot,
    }
}

/// The first scopes of `scopes`, with how many more there are.
fn first_scopes<'a>(scopes: impl ExactSizeIterator<Item = &'a snapshot::Scope>) -> String {
    let more = scopes.len().saturating_sub(PUBLISHED_SCOPES);
    let shown: Vec<String> = scopes
        .take(PUBLISHED_SCOPES)
        .map(|scope| format!("`{}`", cell(scope.as_str())))
        .collect();
    if more > 0 {
        format!("{} 외 {more}", shown.join(", "))
    } else {
        shown.join(", ")
    }
}

/// What the issue's checkout published at `at`: its scopes while the snapshot holds, or that it
/// expired.
fn snapshot_text(tracked: &Tracked, at: Timestamp) -> String {
    let snapshot = match Published::of(&tracked.issue, at) {
        Published::None => return String::new(),
        Published::Unreadable(_) => return "읽을 수 없음".to_owned(),
        Published::Stale(_) => return "만료".to_owned(),
        Published::Current(snapshot) => snapshot,
    };
    if snapshot.scopes_from == ScopesFrom::NoCommand {
        return "게시 중: 범위 명령 없음".to_owned();
    }
    if snapshot.scopes.is_empty() {
        return "게시 중".to_owned();
    }
    format!("게시 중: {}", first_scopes(snapshot.scopes.keys()))
}

fn review_cell(tracked: &Tracked) -> String {
    match &tracked.detail {
        Detail::Unread => "읽지 않음".to_owned(),
        Detail::Read { review, .. } => match review {
            None | Some(Review::Unknown) => "읽을 수 없음".to_owned(),
            Some(Review::NotRequested) => String::new(),
            Some(Review::Requested(url)) => url.markdown_link(),
        },
    }
}

fn runs_cell(tracked: &Tracked, time: &impl Fn(Timestamp) -> String) -> String {
    match &tracked.detail {
        Detail::Unread => "읽지 않음".to_owned(),
        Detail::Read { runs, .. } => match runs {
            Runs::NotRead => String::new(),
            Runs::Unreadable(_) => "읽을 수 없음".to_owned(),
            Runs::Read { running: true, .. } => "도는 중".to_owned(),
            Runs::Read {
                running: false,
                latest: None,
            } => "없음".to_owned(),
            Runs::Read {
                running: false,
                latest: Some(run),
            } => run_cell(run, time),
        },
    }
}

fn run_cell(run: &IssueRun, time: &impl Fn(Timestamp) -> String) -> String {
    let state = match &run.state {
        RunState::InFlight(status) => format!("`{status}`"),
        RunState::Completed => "끝남".to_owned(),
        RunState::Failed => "실패".to_owned(),
        RunState::Cancelled => "취소".to_owned(),
    };
    let mut text = format!(
        "{state} ({})",
        time(run.completed_at.unwrap_or(run.created_at))
    );
    if let Some(failure) = &run.failure {
        let _ = write!(text, ": {}", cell(failure));
    }
    text
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    use serde_json::json;

    use super::super::workspace::tests::{
        conflicting, fake_multica, issue, revision_timeline, write as write_json,
    };
    use super::*;

    fn app(multica: &Multica) -> Scope {
        Scope::named(multica, &["p-app".to_owned()]).unwrap()
    }

    /// Answers `doc get` with what the last write left in `doc.md`, at `revision`.
    fn keep_doc(root: &Path, revision: u64) {
        let content = fs::read_to_string(root.join("doc.md")).unwrap();
        write_json(
            root,
            "doc.json",
            &json!({"id": "doc-1", "title": TITLE, "revision": revision, "content": content}),
        );
    }

    #[test]
    fn a_doc_is_written_when_what_it_says_changed_and_never_over_a_doc_steprail_did_not_write() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let multica = fake_multica(root);
        let zone = TimeZone::UTC;
        let mut parked = issue(1, Some("p-app"), "backlog", 5);
        parked["title"] = "Sign | in".into();
        write_json(
            root,
            "issues.json",
            &json!({"issues": [&parked], "has_more": false}),
        );
        write_json(
            root,
            "timeline-issue-1.json",
            &revision_timeline(("member", "kim"), &[conflicting()], &[]),
        );

        let created = write(&multica, app(&multica), &Target::New, &zone).unwrap();
        assert_eq!(created, Written::Created(DocId::from("doc-1")));
        let content = fs::read_to_string(root.join("doc.md")).unwrap();
        assert!(
            content.starts_with("# 진행 중인 작업\n\n- 모은 때: 2026-")
                && content.contains("- 승인되지 않은 플랜 1건, 멈춘 실행 0건. 진행 중인 이슈는 모두 1건입니다.\n- 모은 사람: Kim.")
                && content.contains("| [APP-1](mention://issue/issue-1) Sign \\| in | App | 1 | backlog에서 승인을 기다립니다 |")
                && content.contains("| [APP-1](mention://issue/issue-1) Sign \\| in | `backlog` | 없음 | 2026-12-03 10:05 | 리비전 1, 승인되지 않음<br>충돌할 수 있는 이슈 APP-3 |  |")
                && !content.contains("## 멈춘 실행"),
            "{content}"
        );
        let marker = content.lines().rev().nth(1).unwrap();
        assert!(
            marker.starts_with("work-in-flight version=0 digest="),
            "{content}"
        );

        keep_doc(root, 3);
        let doc = Target::Existing(DocId::from("doc-1"));
        assert_eq!(
            write(&multica, app(&multica), &doc, &zone).unwrap(),
            Written::Unchanged(DocId::from("doc-1"))
        );
        assert!(!root.join("update-args").exists());

        parked["status"] = "todo".into();
        write_json(
            root,
            "issues.json",
            &json!({"issues": [parked], "has_more": false}),
        );
        write_json(
            root,
            "timeline-issue-1.json",
            &revision_timeline(
                ("member", "kim"),
                &[conflicting()],
                &[("lee", "backlog", "todo")],
            ),
        );
        assert_eq!(
            write(&multica, app(&multica), &doc, &zone).unwrap(),
            Written::Updated(DocId::from("doc-1"))
        );
        let update = fs::read_to_string(root.join("update-args")).unwrap();
        assert!(
            update.starts_with("doc\nupdate\ndoc-1\n--base-revision\n3\n"),
            "{update}"
        );
        assert!(
            fs::read_to_string(root.join("doc.md"))
                .unwrap()
                .contains("리비전 1, 승인한 사람 LEE")
        );

        write_json(
            root,
            "doc.json",
            &json!({"id": "doc-1", "title": TITLE, "revision": 4, "content": "# 진행 중인 작업\n\n사람이 쓴 메모\n"}),
        );
        assert!(matches!(
            write(&multica, app(&multica), &doc, &zone),
            Err(DocError::NotWritten(id)) if id == DocId::from("doc-1")
        ));
    }

    #[test]
    fn an_issue_gathered_from_elsewhere_shows_no_title_and_what_was_not_read_is_counted() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let multica = fake_multica(root);
        let mut waiting = issue(1, Some("p-app"), "todo", 5);
        waiting["blocked_by"] = json!([
            {"id": "issue-9", "identifier": "APP-9", "title": "Secret plan", "closed": false, "via": "manual"},
            {"id": "issue-2", "identifier": "APP-2", "title": "Work 2", "closed": false, "via": "manual"},
        ]);
        write_json(
            root,
            "issues.json",
            &json!({"issues": [waiting, issue(2, Some("p-app"), "todo", 4)], "has_more": false}),
        );
        fs::write(root.join("timeline-issue-2.json"), "not JSON").unwrap();

        let work = workspace::gather(&multica, app(&multica)).unwrap();
        let viewer = multica.signed_in_user().unwrap();
        let shown = render(&work, &viewer, &TimeZone::UTC);

        assert!(
            shown.contains("| [APP-1](mention://issue/issue-1) Work 1 | App | [APP-9](mention://issue/issue-9) (여기 모으지 않은 이슈)<br>[APP-2](mention://issue/issue-2) Work 2 |")
                && !shown.contains("Secret plan")
                && shown.contains("- 이슈 1건은 플랜이나 실행을 읽지 못했습니다.")
                && shown.contains("| 읽을 수 없음 |"),
            "{shown}"
        );
    }

    #[test]
    fn a_doc_names_the_first_scopes_a_holding_snapshot_published_and_says_when_one_expired() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let multica = fake_multica(root);
        let snapshot = |valid_until: &str, scopes: &[&str]| {
            let scopes: serde_json::Map<String, serde_json::Value> = scopes
                .iter()
                .map(|scope| ((*scope).to_owned(), json!("2026-12-03T09:00:00Z")))
                .collect();
            json!({"steprail.snapshot": json!({
                "checkout": "c1", "published_at": "2026-12-03T10:00:00Z", "valid_until": valid_until,
                "base": "a".repeat(40), "scopes": scopes, "paths": ["src/orders.rs"], "paths_total": 1,
            }).to_string()})
        };
        let mut holding = issue(1, Some("p-app"), "todo", 5);
        holding["metadata"] = snapshot(
            "2999-01-01T00:00:00Z",
            &["api:a", "api:b", "api:c", "api:d"],
        );
        let mut expired = issue(2, Some("p-app"), "todo", 4);
        expired["metadata"] = snapshot("2026-01-01T00:00:00Z", &["api:a"]);
        let planned = json!({"scopes": {"unit:y": "2026-12-03T08:00:00Z"}}).to_string();
        expired["metadata"]["steprail.planned_scopes"] = json!(planned);
        let mut planning = issue(4, Some("p-app"), "todo", 2);
        planning["metadata"] = json!({"steprail.planned_scopes": planned});
        write_json(
            root,
            "issues.json",
            &json!({"issues": [holding, expired, issue(3, Some("p-app"), "todo", 3), planning], "has_more": false}),
        );

        let work = workspace::gather(&multica, app(&multica)).unwrap();
        let viewer = multica.signed_in_user().unwrap();
        let shown = render(&work, &viewer, &TimeZone::UTC);
        let described = work.describe();

        assert!(
            shown.contains("| 게시 중: `api:a`, `api:b`, `api:c` 외 1 |\n| [APP-2]")
                && shown.contains("| 만료<br>예정: `unit:y` |\n| [APP-3]")
                && shown.contains("|  |  |\n")
                && shown.contains("| 예정: `unit:y` |\n"),
            "{shown}"
        );
        assert!(
            described.contains("Its checkout published, until 2999-01-01T00:00:00Z, 1 changed paths: `src/orders.rs`")
                && described.contains("Its checkout's snapshot expired at 2026-01-01T00:00:00Z")
                && described.matches("It plans to change these scopes: `unit:y` since 2026-12-03T08:00:00Z").count() == 2,
            "{described}"
        );
    }

    #[test]
    fn a_doc_shows_no_project_only_some_of_the_workspace_can_see_and_gathers_nothing_then() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let multica = fake_multica(root);
        write_json(
            root,
            "projects.json",
            &json!([
                {"id": "p-app", "title": "App", "visibility": "workspace"},
                {"id": "p-secret", "title": "Secret", "visibility": "private"},
            ]),
        );
        let zone = TimeZone::UTC;

        assert!(matches!(
            write(&multica, Scope::Workspace, &Target::New, &zone),
            Err(DocError::WholeWorkspace)
        ));
        let scope = Scope::named(&multica, &["p-app".to_owned(), "p-secret".to_owned()]).unwrap();
        assert!(matches!(
            write(&multica, scope, &Target::New, &zone),
            Err(DocError::NotShared(title)) if title == "Secret"
        ));
        let calls = fs::read_to_string(root.join("calls")).unwrap();
        assert_eq!(calls, "project list\n");
    }
}
