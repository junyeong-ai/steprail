use std::fmt::{self, Write as _};
use std::time::Duration;

use crate::agent_cli::AgentCli;
use crate::checks::Passed;
use crate::git::{CommitSha, LoggedCommit};
use crate::issue_comment::{self, Ask};
use crate::marker;
use crate::pictures::PictureComparison;
use crate::requirement_sources::Drift;
use crate::scope_notice::SharedScope;
use crate::work_in_flight::Unknown;
use steprail_multica::{IssueKey, TimelineEntry};

/// How many outside commits, or places pictured the same, a step report lists before it only
/// counts the rest.
const LISTED: usize = 20;
/// The version of the `step-report` marker's form this Steprail writes and reads.
const VERSION: u32 = 0;
/// The kind of the marker that ends a step report.
pub(crate) const KIND: &str = "step-report";

/// What the step tools post on the issue once a step is committed, for the people following it.
pub(crate) struct StepReport<'a> {
    pub(crate) title: &'a str,
    pub(crate) summary: &'a str,
    pub(crate) commit: &'a CommitSha,
    /// The base commit the step's checks and pictures were taken against.
    pub(crate) base: &'a CommitSha,
    pub(crate) branch: &'a str,
    /// The plan revision the step was made under, or `None` when the issue has none.
    pub(crate) plan: Option<Plan<'a>>,
    pub(crate) checks: Checks<'a>,
    pub(crate) push: Push,
    /// Commits on the branch since the last step commit that the step tools did not make.
    pub(crate) outside_commits: &'a [LoggedCommit],
    /// `None` when the repository declares no pictures command.
    pub(crate) pictures: Option<Pictures<'a>>,
    /// `None` when the work in flight was not gathered for it.
    pub(crate) overlaps: Option<Overlaps<'a>>,
    /// The agent CLI that ended the step, or `None` when it named none a report can carry.
    pub(crate) agent_cli: Option<&'a AgentCli>,
    /// How the requirement sources stood to the plan revision the step was made under, when they
    /// no longer matched it and the contract lets the step go on.
    pub(crate) sources: Option<Drift>,
}

pub(crate) enum Overlaps<'a> {
    Gathered {
        /// Each unfinished issue whose branch changed some of the paths this branch changed, with
        /// those paths.
        overlapping: Vec<(&'a IssueKey, &'a [String])>,
        /// Each unfinished issue whose snapshot names scopes this issue's does, while both hold,
        /// with those scopes.
        sharing: Vec<(&'a IssueKey, &'a [SharedScope])>,
        /// The unfinished issues whose changes nobody can tell.
        unknown: &'a Unknown,
    },
    /// The work in flight could not be gathered.
    Unknown,
}

pub(crate) enum Plan<'a> {
    /// A revision the repository needs no approval of.
    Posted {
        number: u32,
    },
    Approved {
        number: u32,
        by: &'a str,
    },
}

pub(crate) enum Pictures<'a> {
    Compared(&'a PictureComparison),
    /// Why there are none, as the report says it.
    Unpictured(String),
}

pub(crate) enum Checks<'a> {
    /// The base commit has no `steprail.toml`.
    NoContract,
    Passed(&'a [Passed]),
    /// The report is posted by a later call than the one that committed the step, which alone had
    /// each check's result.
    Unrecorded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Push {
    Pushed,
    Failed,
}

impl fmt::Display for StepReport<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let headline = match self.push {
            Push::Pushed => format!("단계를 마쳤습니다: {}", self.title),
            Push::Failed => format!(
                "단계를 커밋했지만 원격 저장소에 올리지 못했습니다: {}",
                self.title
            ),
        };
        let ask = Ask {
            label: "확인할 것",
            items: self.to_check(),
        };
        f.write_str(&issue_comment::opening(&headline, &[ask]))?;
        if !self.summary.trim().is_empty() {
            writeln!(f, "{}\n", self.summary.trim())?;
        }
        writeln!(
            f,
            "- 커밋: `{}`, 브랜치 `{}`",
            self.commit.short(),
            self.branch
        )?;
        match self.plan {
            None => {}
            Some(Plan::Posted { number }) => writeln!(f, "- 플랜: 리비전 {number}")?,
            Some(Plan::Approved { number, by }) => {
                writeln!(f, "- 플랜: 리비전 {number}, 승인한 사람 {by}")?;
            }
        }
        match self.push {
            Push::Pushed => writeln!(f, "- push: 원격 저장소에 올렸습니다.")?,
            Push::Failed => writeln!(f, "- push: 올리지 못했습니다.")?,
        }
        match self.agent_cli {
            Some(agent) => writeln!(f, "- 에이전트 CLI: {} {}", agent.shown, agent.version)?,
            None => writeln!(f, "- 에이전트 CLI: 알리지 않음")?,
        }
        checks(f, &self.checks)?;
        overlaps(f, self.overlaps.as_ref())?;
        sharing(f, self.overlaps.as_ref())?;
        outside_commits(f, self.outside_commits)?;
        let pictured = match &self.pictures {
            None => "none",
            Some(Pictures::Unpictured(reason)) => {
                writeln!(f, "\n#### 사진\n\n{reason}")?;
                "unpictured"
            }
            Some(Pictures::Compared(comparison)) => {
                pictures(f, comparison)?;
                "compared"
            }
        };
        write!(
            f,
            "\n{}",
            marker::block(
                KIND,
                &format!(
                    "version={VERSION} commit={} base={} pictures={pictured}{}",
                    self.commit,
                    self.base,
                    self.agent_cli.map_or_else(String::new, agent_fields)
                )
            )
        )
    }
}

/// The marker fields naming `agent`, each after a space.
fn agent_fields(agent: &AgentCli) -> String {
    let mut fields = format!(
        " agent_cli={} agent_cli_version={}",
        agent.name, agent.version
    );
    if let Some(session) = &agent.session {
        let _ = write!(fields, " session={session}");
    }
    fields
}

/// What the latest step report of a commit says of its pictures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Pictured {
    /// No step report of the commit is on the issue.
    NoReport,
    /// Compared with the pictures of `base`, the base commit then.
    Compared { base: CommitSha },
    /// The pictures could not be taken; the report says why.
    Unpictured,
    /// The repository declared no pictures command then.
    NotDeclared,
    /// Its marker is one this Steprail cannot read: a newer form, or broken.
    Unreadable,
}

/// The markers of the step reports of `commit` in `timeline`, oldest first, leaving out deleted
/// comments.
fn markers_of<'a>(
    timeline: &'a [TimelineEntry],
    commit: &CommitSha,
) -> impl Iterator<Item = marker::Found<'a>> {
    let commit = commit.to_string();
    timeline
        .iter()
        .filter_map(|entry| match entry {
            TimelineEntry::Comment(comment) if !comment.deleted => Some(comment),
            TimelineEntry::Comment(_) | TimelineEntry::StatusChanged(_) => None,
        })
        .filter_map(|comment| marker::last(&comment.content, KIND))
        .filter(move |found| marker::field(found.fields, "commit") == Some(commit.as_str()))
}

/// Whether `timeline` holds a step report of `commit`.
pub(crate) fn reported(timeline: &[TimelineEntry], commit: &CommitSha) -> bool {
    markers_of(timeline, commit).next().is_some()
}

/// What the latest step report of `commit` in `timeline` says of its pictures.
pub(crate) fn pictured(timeline: &[TimelineEntry], commit: &CommitSha) -> Pictured {
    let version = VERSION.to_string();
    let mut pictured = Pictured::NoReport;
    for found in markers_of(timeline, commit) {
        let field = |key| marker::field(found.fields, key);
        let current = found.closed && field("version") == Some(version.as_str());
        pictured = match (current, field("pictures")) {
            (true, Some("compared")) => field("base")
                .and_then(CommitSha::parse)
                .map_or(Pictured::Unreadable, |base| Pictured::Compared { base }),
            (true, Some("unpictured")) => Pictured::Unpictured,
            (true, Some("none")) => Pictured::NotDeclared,
            _ => Pictured::Unreadable,
        };
    }
    pictured
}

impl StepReport<'_> {
    /// What the people following the issue should look into: what did not go as a step should.
    fn to_check(&self) -> Vec<String> {
        let mut items = Vec::new();
        if let Some(drift) = self.sources {
            items.push(format!(
                "{} 이 단계는 그 리비전의 플랜대로 커밋했습니다.",
                drift.in_korean()
            ));
        }
        if self.push == Push::Failed {
            items.push(
                "원격 저장소에 올렸다는 답을 받지 못해, 원격 저장소에 이 커밋이 없을 수 있습니다."
                    .to_owned(),
            );
        }
        if !self.outside_commits.is_empty() {
            items.push(format!(
                "지난 단계 뒤에 단계 도구 밖에서 만든 커밋이 {}개 있습니다. 트레일러가 없어 git에는 이 이슈의 작업으로 남지 않습니다.",
                self.outside_commits.len()
            ));
        }
        if let Some(Overlaps::Gathered { overlapping, .. }) = &self.overlaps
            && !overlapping.is_empty()
        {
            let keys: Vec<String> = overlapping.iter().map(|(key, _)| key.to_string()).collect();
            items.push(format!(
                "함께 바꾼 경로가 있는 진행 중인 다른 이슈: {}.",
                keys.join(", ")
            ));
        }
        if let Some(Overlaps::Gathered { sharing, .. }) = &self.overlaps
            && !sharing.is_empty()
        {
            let keys: Vec<String> = sharing.iter().map(|(key, _)| key.to_string()).collect();
            items.push(format!(
                "범위를 함께 내는 진행 중인 다른 이슈: {}.",
                keys.join(", ")
            ));
        }
        items
    }
}

/// The checks that passed, in a table.
fn checks(f: &mut fmt::Formatter<'_>, checks: &Checks<'_>) -> fmt::Result {
    f.write_str("\n#### 검사\n\n")?;
    match checks {
        Checks::NoContract => writeln!(
            f,
            "기준 커밋에 `steprail.toml`이 없어 돌린 검사가 없습니다."
        ),
        Checks::Passed([]) => writeln!(f, "저장소 계약이 선언한 검사가 없습니다."),
        Checks::Passed(passed) => f.write_str(&passed_table(passed)),
        Checks::Unrecorded => writeln!(
            f,
            "단계를 커밋한 호출이 이 보고를 올리지 못해 나중에 올렸습니다. 단계 도구는 단계마다 도는 검사가 모두 통과해야 단계 커밋을 만들지만, 검사마다의 결과는 커밋한 호출에만 있었습니다."
        ),
    }
}

/// The scopes this issue's snapshot shares with other unfinished issues', when any does.
fn sharing(f: &mut fmt::Formatter<'_>, overlaps: Option<&Overlaps<'_>>) -> fmt::Result {
    let Some(Overlaps::Gathered { sharing, .. }) = overlaps else {
        return Ok(());
    };
    if sharing.is_empty() {
        return Ok(());
    }
    f.write_str("\n#### 범위\n\n이 이슈가 게시한 범위를 진행 중인 다른 이슈의 게시도 냅니다.\n\n")?;
    for (key, shared) in sharing {
        let scopes: Vec<String> = shared
            .iter()
            .map(|shared| format!("`{}`", shared.scope))
            .collect();
        writeln!(f, "- {key}: {}", scopes.join(", "))?;
    }
    Ok(())
}

/// The paths this branch and other unfinished issues' branches both changed, each issue's folded.
fn overlaps(f: &mut fmt::Formatter<'_>, overlaps: Option<&Overlaps<'_>>) -> fmt::Result {
    let (overlapping, unknown) = match overlaps {
        None => return Ok(()),
        Some(Overlaps::Unknown) => {
            return writeln!(
                f,
                "\n#### 겹침\n\n진행 중인 다른 이슈를 읽지 못해 알 수 없습니다."
            );
        }
        Some(Overlaps::Gathered {
            overlapping,
            unknown,
            ..
        }) => (overlapping, *unknown),
    };
    f.write_str("\n#### 겹침\n\n")?;
    if overlapping.is_empty() {
        writeln!(
            f,
            "push했거나 게시한 다른 이슈의 일과 함께 바꾼 경로가 없습니다."
        )?;
    }
    for (key, paths) in overlapping {
        write!(
            f,
            "{key}\n\n{}\n",
            issue_comment::folded(
                &format!("함께 바꾼 경로 {}개", paths.len()),
                &listed(paths, "개", |path| format!("`{path}`")),
            )
        )?;
    }
    if unknown.is_empty() {
        return Ok(());
    }
    f.write_str("\n무엇을 바꿨는지 알 수 없는 이슈가 있습니다.\n\n")?;
    for (why, keys) in [
        ("브랜치를 기록하지 않은 이슈", &unknown.no_branch),
        (
            "브랜치를 push하지도 게시하지도 않은 이슈",
            &unknown.not_pushed,
        ),
        (
            "게시가 만료되고 브랜치를 push하지 않은 이슈",
            &unknown.expired,
        ),
        ("브랜치나 스냅숏을 읽지 못한 이슈", &unknown.unreadable),
    ] {
        if keys.is_empty() {
            continue;
        }
        let shown: Vec<String> = keys.iter().take(LISTED).map(ToString::to_string).collect();
        write!(f, "- {why} {}개: {}", keys.len(), shown.join(", "))?;
        if keys.len() > LISTED {
            f.write_str(", …")?;
        }
        f.write_str("\n")?;
    }
    Ok(())
}

/// The commits on the branch since the last step commit that the step tools did not make, folded.
fn outside_commits(f: &mut fmt::Formatter<'_>, commits: &[LoggedCommit]) -> fmt::Result {
    if commits.is_empty() {
        return Ok(());
    }
    write!(
        f,
        "\n#### 단계 도구 밖의 커밋\n\n{}",
        issue_comment::folded(
            &format!("커밋 {}개", commits.len()),
            &listed(commits, "개", |commit| format!(
                "`{}` {}",
                commit.sha.short(),
                commit.subject
            )),
        )
    )
}

/// The picture comparison: its counts, the pictures that differ side by side, and the places and
/// states pictured the same, folded.
fn pictures(f: &mut fmt::Formatter<'_>, comparison: &PictureComparison) -> fmt::Result {
    let (changed, added, removed) = comparison.counts();
    writeln!(
        f,
        "\n#### 사진\n\n바뀐 곳 {changed}, 더한 곳 {added}, 뺀 곳 {removed}, 같은 곳 {}",
        comparison.same.len()
    )?;
    if !comparison.differ.is_empty() {
        writeln!(
            f,
            "\n| 곳 | 상태 | 이전 | 이후 |\n| --- | --- | --- | --- |"
        )?;
        let image = |alt: &str, file: Option<&str>| {
            file.map_or_else(|| "없음".to_owned(), |file| format!("![{alt}](./{file})"))
        };
        for differs in &comparison.differ {
            writeln!(
                f,
                "| `{}` | `{}` | {} | {} |",
                differs.place,
                differs.state,
                image("이전", differs.base.as_deref()),
                image("이후", differs.step.as_deref())
            )?;
        }
    }
    if !comparison.same.is_empty() {
        write!(
            f,
            "\n{}",
            issue_comment::folded(
                &format!("같은 곳 {}곳", comparison.same.len()),
                &listed(&comparison.same, "곳", |(place, state)| format!(
                    "`{place}`(`{state}`)"
                )),
            )
        )?;
    }
    Ok(())
}

/// `items` as a Markdown list of up to [`LISTED`] entries, each as `entry` writes it, then how many
/// more there are, counted in `unit`.
fn listed<T>(items: &[T], unit: &str, entry: impl Fn(&T) -> String) -> String {
    let mut text = String::new();
    for item in items.iter().take(LISTED) {
        let _ = writeln!(text, "- {}", entry(item));
    }
    if let Some(rest) = items.len().checked_sub(LISTED).filter(|rest| *rest > 0) {
        let _ = writeln!(text, "- 그 밖에 {rest}{unit}");
    }
    text
}

/// The checks that passed, as a table of their names and how long each took.
pub(crate) fn passed_table(passed: &[Passed]) -> String {
    let mut table = "| 검사 | 걸린 시간 |\n| --- | --- |\n".to_owned();
    for check in passed {
        let _ = writeln!(
            table,
            "| `{}` | {} |",
            check.name.as_ref(),
            elapsed(check.took)
        );
    }
    table
}

/// A duration as people read it in a report: `3초`, `1분 5초`, `1시간 2분`.
fn elapsed(took: Duration) -> String {
    let seconds = took.as_secs();
    match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
        (0, 0, 0) => "1초 미만".to_owned(),
        (0, 0, s) => format!("{s}초"),
        (0, m, 0) => format!("{m}분"),
        (0, m, s) => format!("{m}분 {s}초"),
        (h, 0, _) => format!("{h}시간"),
        (h, m, _) => format!("{h}시간 {m}분"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(sha: &str, subject: &str) -> LoggedCommit {
        LoggedCommit {
            sha: CommitSha::from_hex(sha),
            subject: subject.to_owned(),
            issues: Vec::new(),
            plan_revision: None,
        }
    }

    #[test]
    fn a_report_names_the_commit_the_checks_and_the_outside_commits() {
        let sha = CommitSha::from_hex("0123456789abcdef0123456789abcdef01234567");
        let passed = [
            Passed {
                name: "fmt".to_owned().try_into().unwrap(),
                took: Duration::from_millis(2_400),
            },
            Passed {
                name: "test".to_owned().try_into().unwrap(),
                took: Duration::from_secs(65),
            },
        ];
        let outside = [commit("fedcba9876543210fedcba9876543210fedcba98", "wip")];
        let report = StepReport {
            title: "로그인 화면에 오류 문구를 더한다",
            summary: "  비밀번호가 틀리면 이유를 보여 준다.\n",
            commit: &sha,
            base: &sha,
            branch: "steprail/APP-12",
            plan: Some(Plan::Approved {
                number: 2,
                by: "Lee",
            }),
            checks: Checks::Passed(&passed),
            push: Push::Failed,
            outside_commits: &outside,
            pictures: None,
            overlaps: None,
            agent_cli: Some(&AgentCli {
                name: "claude-code".to_owned(),
                shown: "Claude Code".to_owned(),
                version: "2.1.336".to_owned(),
                session: Some("3d4ea54a-b23f-4cbf-83d5-3c819cb0d724".to_owned()),
            }),
            sources: None,
        };
        assert_eq!(
            report.to_string(),
            "단계를 커밋했지만 원격 저장소에 올리지 못했습니다: 로그인 화면에 오류 문구를 더한다

> **확인할 것**
> - 원격 저장소에 올렸다는 답을 받지 못해, 원격 저장소에 이 커밋이 없을 수 있습니다.
> - 지난 단계 뒤에 단계 도구 밖에서 만든 커밋이 1개 있습니다. 트레일러가 없어 git에는 이 이슈의 작업으로 남지 않습니다.

비밀번호가 틀리면 이유를 보여 준다.

- 커밋: `0123456789ab`, 브랜치 `steprail/APP-12`
- 플랜: 리비전 2, 승인한 사람 Lee
- push: 올리지 못했습니다.
- 에이전트 CLI: Claude Code 2.1.336

#### 검사

| 검사 | 걸린 시간 |
| --- | --- |
| `fmt` | 2초 |
| `test` | 1분 5초 |

#### 단계 도구 밖의 커밋

<details>
<summary>커밋 1개</summary>

- `fedcba987654` wip

</details>

```steprail
step-report version=0 commit=0123456789abcdef0123456789abcdef01234567 base=0123456789abcdef0123456789abcdef01234567 pictures=none agent_cli=claude-code agent_cli_version=2.1.336 session=3d4ea54a-b23f-4cbf-83d5-3c819cb0d724
```
"
        );
    }

    #[test]
    fn a_report_without_checks_says_why() {
        let sha = CommitSha::from_hex("0123456789abcdef0123456789abcdef01234567");
        let report = |checks| {
            StepReport {
                title: "t",
                summary: "",
                commit: &sha,
                base: &sha,
                branch: "b",
                plan: None,
                checks,
                push: Push::Pushed,
                outside_commits: &[],
                pictures: None,
                overlaps: None,
                agent_cli: None,
                sources: None,
            }
            .to_string()
        };
        let no_contract = report(Checks::NoContract);
        assert!(
            no_contract.starts_with("단계를 마쳤습니다: t\n\n- 커밋:")
                && no_contract.contains(
                    "#### 검사\n\n기준 커밋에 `steprail.toml`이 없어 돌린 검사가 없습니다.\n"
                ),
            "{no_contract}"
        );
        assert!(
            report(Checks::Passed(&[]))
                .contains("#### 검사\n\n저장소 계약이 선언한 검사가 없습니다.\n")
        );
    }

    #[test]
    fn many_outside_commits_are_counted_past_the_listed_ones() {
        let sha = CommitSha::from_hex("0123456789abcdef0123456789abcdef01234567");
        let outside: Vec<LoggedCommit> = (0..LISTED + 3).map(|_| commit("abcdef", "x")).collect();
        let shown = StepReport {
            title: "t",
            summary: "",
            commit: &sha,
            base: &sha,
            branch: "b",
            plan: None,
            checks: Checks::NoContract,
            push: Push::Pushed,
            outside_commits: &outside,
            pictures: None,
            overlaps: None,
            agent_cli: None,
            sources: None,
        }
        .to_string();
        assert_eq!(shown.matches("- `abcdef` x\n").count(), LISTED);
        assert!(
            shown.contains("<summary>커밋 23개</summary>")
                && shown.contains("- 그 밖에 3개\n\n</details>\n"),
            "{shown}"
        );
    }

    #[test]
    fn a_report_lists_the_places_pictured_the_same() {
        let sha = CommitSha::from_hex("0123456789abcdef0123456789abcdef01234567");
        let comparison = PictureComparison {
            differ: vec![crate::pictures::Differs {
                place: "home".to_owned(),
                state: "new".to_owned(),
                base: None,
                step: Some("step/1.png".to_owned()),
            }],
            same: vec![("settings".to_owned(), "empty".to_owned())],
            files: vec!["step/1.png".to_owned()],
        };
        let shown = StepReport {
            title: "t",
            summary: "",
            commit: &sha,
            base: &sha,
            branch: "b",
            plan: None,
            checks: Checks::NoContract,
            push: Push::Pushed,
            outside_commits: &[],
            pictures: Some(Pictures::Compared(&comparison)),
            overlaps: None,
            agent_cli: None,
            sources: None,
        }
        .to_string();
        assert!(
            shown.contains(
                "#### 사진\n\n바뀐 곳 0, 더한 곳 1, 뺀 곳 0, 같은 곳 1\n\n| 곳 | 상태 | 이전 | 이후 |\n| --- | --- | --- | --- |\n| `home` | `new` | 없음 | ![이후](./step/1.png) |\n\n<details>\n<summary>같은 곳 1곳</summary>\n\n- `settings`(`empty`)\n\n</details>\n"
            ) && shown.ends_with(" pictures=compared\n```\n"),
            "{shown}"
        );
    }

    #[test]
    fn the_latest_report_of_a_commit_says_how_its_pictures_went() {
        let (step, other, base) = (
            CommitSha::from_hex(&"b".repeat(40)),
            CommitSha::from_hex(&"c".repeat(40)),
            CommitSha::from_hex(&"1".repeat(40)),
        );
        let posted = |commit: &CommitSha, pictures: Option<Pictures<'_>>| {
            StepReport {
                title: "t",
                summary: "",
                commit,
                base: &base,
                branch: "b",
                plan: None,
                checks: Checks::NoContract,
                push: Push::Pushed,
                outside_commits: &[],
                pictures,
                overlaps: None,
                agent_cli: None,
                sources: None,
            }
            .to_string()
        };
        let comment = |id: &str, content: &str| {
            let at = "2026-12-03T10:00:00Z".parse().unwrap();
            TimelineEntry::Comment(steprail_multica::Comment {
                id: steprail_multica::CommentId::from(id),
                author: steprail_multica::Actor::System,
                parent: None,
                content: content.to_owned(),
                created_at: at,
                updated_at: at,
                deleted: false,
                revision: None,
            })
        };
        let unpictured = posted(&step, Some(Pictures::Unpictured("x".to_owned())));
        let timeline = [
            comment("c1", &posted(&step, None)),
            comment("c2", &unpictured),
            comment("c3", &posted(&other, None)),
        ];
        assert_eq!(pictured(&timeline, &step), Pictured::Unpictured);
        assert_eq!(pictured(&timeline, &other), Pictured::NotDeclared);
        assert_eq!(pictured(&timeline[..0], &step), Pictured::NoReport);
        let broken = [comment("c4", unpictured.trim_end_matches("```\n"))];
        assert_eq!(pictured(&broken, &step), Pictured::Unreadable);
    }

    #[test]
    fn durations_read_as_people_say_them() {
        let read = |seconds| elapsed(Duration::from_secs(seconds));
        assert_eq!(elapsed(Duration::from_millis(300)), "1초 미만");
        assert_eq!(read(3), "3초");
        assert_eq!(read(120), "2분");
        assert_eq!(read(65), "1분 5초");
        assert_eq!(read(3600), "1시간");
        assert_eq!(read(3725), "1시간 2분");
    }
}
