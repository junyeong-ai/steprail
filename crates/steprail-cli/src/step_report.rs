use std::fmt;
use std::time::Duration;

use crate::checks::Passed;
use crate::git::{CommitSha, LoggedCommit};

/// How many outside commits a step report lists before it only counts the rest.
const LISTED_OUTSIDE_COMMITS: usize = 20;

/// What the step tools post on the issue once a step is committed, for the people following it.
pub(crate) struct StepReport<'a> {
    pub(crate) title: &'a str,
    pub(crate) summary: &'a str,
    pub(crate) commit: &'a CommitSha,
    pub(crate) branch: &'a str,
    pub(crate) checks: Checks<'a>,
    pub(crate) push: Push,
    /// Commits on the branch since the last step commit that the step tools did not make.
    pub(crate) outside_commits: &'a [LoggedCommit],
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
        match self.checks {
            Checks::NoContract => writeln!(
                f,
                "- 검사: 기준 커밋에 `steprail.toml`이 없어 돌린 검사가 없습니다."
            )?,
            Checks::Passed([]) => writeln!(f, "- 검사: 저장소 계약이 선언한 검사가 없습니다.")?,
            Checks::Passed(passed) => {
                let passed: Vec<String> = passed
                    .iter()
                    .map(|check| format!("`{}` 통과({})", check.name.as_ref(), elapsed(check.took)))
                    .collect();
                writeln!(f, "- 검사: {}", passed.join(", "))?;
            }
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
            for commit in self.outside_commits.iter().take(LISTED_OUTSIDE_COMMITS) {
                writeln!(f, "  - `{}` {}", commit.sha.short(), commit.subject)?;
            }
            if let Some(rest) = self
                .outside_commits
                .len()
                .checked_sub(LISTED_OUTSIDE_COMMITS)
                .filter(|rest| *rest > 0)
            {
                writeln!(f, "  - 그 밖에 {rest}개")?;
            }
        }
        Ok(())
    }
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
            checks: Checks::Passed(&passed),
            push: Push::Failed,
            outside_commits: &outside,
        };
        assert_eq!(
            report.to_string(),
            "### 단계: 로그인 화면에 오류 문구를 더한다

비밀번호가 틀리면 이유를 보여 준다.

- 커밋: `0123456789ab`, 브랜치 `steprail/APP-12`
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
                checks,
                push: Push::Pushed,
                outside_commits: &[],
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
        let outside: Vec<LoggedCommit> = (0..LISTED_OUTSIDE_COMMITS + 3)
            .map(|_| commit("abcdef", "x"))
            .collect();
        let shown = StepReport {
            title: "t",
            summary: "",
            commit: &sha,
            branch: "b",
            checks: Checks::NoContract,
            push: Push::Pushed,
            outside_commits: &outside,
        }
        .to_string();
        assert_eq!(
            shown.matches("  - `abcdef` x\n").count(),
            LISTED_OUTSIDE_COMMITS
        );
        assert!(shown.ends_with("  - 그 밖에 3개\n"), "{shown}");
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
