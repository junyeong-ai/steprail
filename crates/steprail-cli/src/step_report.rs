use std::fmt;
use std::time::Duration;

use crate::checks::Passed;
use crate::git::{CommitSha, LoggedCommit};
use crate::pictures::PictureComparison;
use steprail_multica::IssueKey;

/// How many outside commits, or places pictured the same, a step report lists before it only
/// counts the rest.
const LISTED: usize = 20;

/// What the step tools post on the issue once a step is committed, for the people following it.
pub(crate) struct StepReport<'a> {
    pub(crate) title: &'a str,
    pub(crate) summary: &'a str,
    pub(crate) commit: &'a CommitSha,
    pub(crate) branch: &'a str,
    /// The plan revision the step was made under, or `None` when the issue has none.
    pub(crate) plan: Option<Plan<'a>>,
    pub(crate) checks: Checks<'a>,
    pub(crate) push: Push,
    /// Commits on the branch since the last step commit that the step tools did not make.
    pub(crate) outside_commits: &'a [LoggedCommit],
    /// `None` when the repository declares no pictures command.
    pub(crate) pictures: Option<Pictures<'a>>,
    /// `None` when the issue is in no project.
    pub(crate) overlaps: Option<Overlaps<'a>>,
}

pub(crate) enum Overlaps<'a> {
    Gathered {
        /// Each unfinished issue whose branch changed some of the paths this branch changed, with
        /// those paths.
        overlapping: Vec<(&'a IssueKey, &'a [String])>,
        /// How many unfinished issues have changes nobody can tell.
        unknown: usize,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Push {
    Pushed,
    Failed,
}

impl fmt::Display for StepReport<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "### 단계: {}", self.title)?;
        if !self.summary.trim().is_empty() {
            writeln!(f, "\n{}", self.summary.trim())?;
        }
        writeln!(
            f,
            "\n- 커밋: `{}`, 브랜치 `{}`",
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
        match self.checks {
            Checks::NoContract => writeln!(
                f,
                "- 검사: 기준 커밋에 `steprail.toml`이 없어 돌린 검사가 없습니다."
            )?,
            Checks::Passed([]) => writeln!(f, "- 검사: 저장소 계약이 선언한 검사가 없습니다.")?,
            Checks::Passed(passed) => writeln!(f, "- 검사: {}", passed_in_korean(passed))?,
        }
        match self.push {
            Push::Pushed => writeln!(f, "- push: 원격 저장소에 올렸습니다.")?,
            Push::Failed => writeln!(
                f,
                "- push: 원격 저장소에 올리지 못했습니다. 이 커밋은 아직 작업한 checkout에만 있습니다."
            )?,
        }
        if !self.outside_commits.is_empty() {
            writeln!(
                f,
                "- 지난 단계 뒤에 단계 도구 밖에서 만든 커밋이 {}개 있습니다. 트레일러가 없어 git에는 이 이슈의 작업으로 남지 않습니다.",
                self.outside_commits.len()
            )?;
            for commit in self.outside_commits.iter().take(LISTED) {
                writeln!(f, "  - `{}` {}", commit.sha.short(), commit.subject)?;
            }
            if let Some(rest) = self
                .outside_commits
                .len()
                .checked_sub(LISTED)
                .filter(|rest| *rest > 0)
            {
                writeln!(f, "  - 그 밖에 {rest}개")?;
            }
        }
        overlaps(f, self.overlaps.as_ref())?;
        match &self.pictures {
            None => Ok(()),
            Some(Pictures::Unpictured(reason)) => writeln!(f, "- 사진: {reason}"),
            Some(Pictures::Compared(comparison)) => pictures(f, comparison),
        }
    }
}

/// The paths this branch and other unfinished issues' branches both changed.
fn overlaps(f: &mut fmt::Formatter<'_>, overlaps: Option<&Overlaps<'_>>) -> fmt::Result {
    let (overlapping, unknown) = match overlaps {
        None => return Ok(()),
        Some(Overlaps::Unknown) => {
            return writeln!(f, "- 겹침: 진행 중인 다른 이슈를 읽지 못해 알 수 없습니다.");
        }
        Some(Overlaps::Gathered {
            overlapping,
            unknown,
        }) => (overlapping, *unknown),
    };
    if overlapping.is_empty() {
        writeln!(
            f,
            "- 겹침: push된 다른 이슈의 브랜치와 함께 바꾼 경로가 없습니다."
        )?;
    } else {
        writeln!(
            f,
            "- 겹침: 진행 중인 다른 이슈의 브랜치와 함께 바꾼 경로가 있습니다."
        )?;
        for (key, paths) in overlapping {
            let listed: Vec<String> = paths
                .iter()
                .take(LISTED)
                .map(|path| format!("`{path}`"))
                .collect();
            let rest = paths.len().saturating_sub(LISTED);
            if rest > 0 {
                writeln!(f, "  - {key}: {} 그 밖에 {rest}개", listed.join(", "))?;
            } else {
                writeln!(f, "  - {key}: {}", listed.join(", "))?;
            }
        }
    }
    if unknown > 0 {
        writeln!(
            f,
            "  - 브랜치를 push하지 않았거나 읽지 못한 이슈 {unknown}개는 알 수 없습니다."
        )?;
    }
    Ok(())
}

/// The picture comparison: its counts, the pictures that differ side by side, and the places and
/// states pictured the same.
fn pictures(f: &mut fmt::Formatter<'_>, comparison: &PictureComparison) -> fmt::Result {
    let (changed, added, removed) = comparison.counts();
    writeln!(
        f,
        "- 사진: 바뀐 곳 {changed}, 더한 곳 {added}, 뺀 곳 {removed}, 같은 곳 {}",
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
        let listed: Vec<String> = comparison
            .same
            .iter()
            .take(LISTED)
            .map(|(place, state)| format!("`{place}`(`{state}`)"))
            .collect();
        write!(f, "\n같은 곳: {}", listed.join(", "))?;
        match comparison
            .same
            .len()
            .checked_sub(LISTED)
            .filter(|rest| *rest > 0)
        {
            Some(rest) => writeln!(f, ", 그 밖에 {rest}곳")?,
            None => writeln!(f)?,
        }
    }
    Ok(())
}

/// A duration as people read it in a report: `3초`, `1분 5초`, `1시간 2분`.
/// The checks that passed, as an issue comment names them: `` `lint` 통과(3초), `test` 통과(1분) ``.
pub(crate) fn passed_in_korean(passed: &[Passed]) -> String {
    passed
        .iter()
        .map(|check| format!("`{}` 통과({})", check.name.as_ref(), elapsed(check.took)))
        .collect::<Vec<_>>()
        .join(", ")
}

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
        };
        assert_eq!(
            report.to_string(),
            "### 단계: 로그인 화면에 오류 문구를 더한다

비밀번호가 틀리면 이유를 보여 준다.

- 커밋: `0123456789ab`, 브랜치 `steprail/APP-12`
- 플랜: 리비전 2, 승인한 사람 Lee
- 검사: `fmt` 통과(2초), `test` 통과(1분 5초)
- push: 원격 저장소에 올리지 못했습니다. 이 커밋은 아직 작업한 checkout에만 있습니다.
- 지난 단계 뒤에 단계 도구 밖에서 만든 커밋이 1개 있습니다. 트레일러가 없어 git에는 이 이슈의 작업으로 남지 않습니다.
  - `fedcba987654` wip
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
                branch: "b",
                plan: None,
                checks,
                push: Push::Pushed,
                outside_commits: &[],
                pictures: None,
                overlaps: None,
            }
            .to_string()
        };
        assert!(
            report(Checks::NoContract)
                .contains("- 검사: 기준 커밋에 `steprail.toml`이 없어 돌린 검사가 없습니다.\n")
        );
        assert!(
            report(Checks::Passed(&[])).contains("- 검사: 저장소 계약이 선언한 검사가 없습니다.\n")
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
            branch: "b",
            plan: None,
            checks: Checks::NoContract,
            push: Push::Pushed,
            outside_commits: &outside,
            pictures: None,
            overlaps: None,
        }
        .to_string();
        assert_eq!(shown.matches("  - `abcdef` x\n").count(), LISTED);
        assert!(shown.ends_with("  - 그 밖에 3개\n"), "{shown}");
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
            branch: "b",
            plan: None,
            checks: Checks::NoContract,
            push: Push::Pushed,
            outside_commits: &[],
            pictures: Some(Pictures::Compared(&comparison)),
            overlaps: None,
        }
        .to_string();
        assert!(
            shown.ends_with(
                "- 사진: 바뀐 곳 0, 더한 곳 1, 뺀 곳 0, 같은 곳 1\n\n| 곳 | 상태 | 이전 | 이후 |\n| --- | --- | --- | --- |\n| `home` | `new` | 없음 | ![이후](./step/1.png) |\n\n같은 곳: `settings`(`empty`)\n"
            ),
            "{shown}"
        );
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
