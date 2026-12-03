//! The pull request the step tools open, or update, when the agent hands an issue's work over for
//! review: the repository contract's command runs it, and the issue is told where it is.

use std::fmt;
use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write as _};
use std::path::Path;
use std::process::{Command, Stdio};

use steprail_contract::PullRequestCommand;
use steprail_multica::{IssueId, IssueKey, TimelineEntry};

use crate::approval::{Approved, Unapproved};
use crate::checks::Passed;
use crate::git::{CommitSha, LoggedCommit};
use crate::issue_comment::{self, Ask};
use crate::plan_revision::PlanRevision;
use crate::step_report;
use crate::timeout::{Failed, run_bounded};
use crate::{marker, output};

/// What the command is asked to open.
pub(crate) struct Request<'a> {
    pub(crate) title: &'a str,
    /// Markdown.
    pub(crate) body: &'a str,
    pub(crate) issue_key: &'a IssueKey,
    pub(crate) issue_branch: &'a str,
    pub(crate) base_branch: &'a str,
}

/// The `http` or `https` URL of a pull request, in printable ASCII without spaces or angle
/// brackets, so it stands in a comment as a Markdown autolink and as nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PullRequestUrl(String);

impl PullRequestUrl {
    fn parse(line: &str) -> Option<Self> {
        let rest = line
            .strip_prefix("https://")
            .or_else(|| line.strip_prefix("http://"))?;
        let has_host = rest
            .split(['/', '?', '#'])
            .next()
            .is_some_and(|host| !host.is_empty());
        let plain = line
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b'<' && byte != b'>');
        (has_host && plain).then(|| Self(line.to_owned()))
    }
}

impl fmt::Display for PullRequestUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why the command opened no pull request the step tools can point to.
#[derive(Debug, thiserror::Error)]
pub(crate) enum Unopened {
    #[error("cannot run the pull request command: {0}")]
    Io(#[from] io::Error),
    #[error("the pull request command {failed}. Its output:\n{output}")]
    Failed { failed: Failed, output: String },
    #[error(
        "the pull request command exited zero, but the last line of its standard output is {last:?}, not the pull request's http or https URL. Its output:\n{output}"
    )]
    NoUrl { last: String, output: String },
}

/// Runs `command` at `root` for `request`, with the body in a file of its own, and reads the URL
/// it prints last.
pub(crate) fn open(
    root: &Path,
    command: &PullRequestCommand,
    request: &Request<'_>,
) -> Result<PullRequestUrl, Unopened> {
    let mut body = tempfile::NamedTempFile::new()?;
    body.write_all(request.body.as_bytes())?;
    body.flush()?;
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    let ran = run_bounded(
        Command::new("sh")
            .arg("-c")
            .arg(command.run.as_ref())
            .current_dir(root)
            .env(PullRequestCommand::TITLE_VARIABLE, request.title)
            .env(PullRequestCommand::BODY_FILE_VARIABLE, body.path())
            .env(
                PullRequestCommand::ISSUE_KEY_VARIABLE,
                request.issue_key.as_ref(),
            )
            .env(
                PullRequestCommand::ISSUE_BRANCH_VARIABLE,
                request.issue_branch,
            )
            .env(
                PullRequestCommand::BASE_BRANCH_VARIABLE,
                request.base_branch,
            )
            .stdin(Stdio::null())
            .stdout(stdout.try_clone()?)
            .stderr(stderr.try_clone()?),
        command.timeout,
    )?;
    let printed = read_all(&mut stdout)?;
    let mut written = printed.clone();
    written.extend(read_all(&mut stderr)?);
    let output = output::tail(&written);
    if let Err(failed) = ran {
        return Err(Unopened::Failed { failed, output });
    }
    let printed = String::from_utf8_lossy(&printed);
    let last = printed
        .lines()
        .map(str::trim)
        .rfind(|line| !line.is_empty())
        .unwrap_or_default();
    PullRequestUrl::parse(last).ok_or_else(|| Unopened::NoUrl {
        last: last.to_owned(),
        output,
    })
}

fn read_all(file: &mut fs::File) -> io::Result<Vec<u8>> {
    file.seek(SeekFrom::Start(0))?;
    let mut read = Vec::new();
    file.read_to_end(&mut read)?;
    Ok(read)
}

/// The version of the `pull-request` marker's form this Steprail writes and reads.
const VERSION: u32 = 0;
/// The kind of the marker that ends a pull request report.
const KIND: &str = "pull-request";
/// How many commits a pull request report lists before it only counts the rest.
const LISTED: usize = 20;

/// What the step tools post on the issue once its pull request is opened or updated: a review
/// summary of what the pull request holds, so its reviewers need not read back through the issue.
pub(crate) struct PullRequestReport<'a> {
    pub(crate) title: &'a str,
    pub(crate) url: &'a PullRequestUrl,
    pub(crate) issue_branch: &'a str,
    pub(crate) base_branch: &'a str,
    pub(crate) head: &'a CommitSha,
    pub(crate) passed: &'a [Passed],
    /// The commits the pull request holds since the base commit, oldest first.
    pub(crate) commits: &'a [Held<'a>],
    /// The issue's latest plan revision, or `None` when it has none.
    pub(crate) plan: Option<PlanApproval<'a>>,
    /// Where the pictures of the change are, or `None` when the repository declares no pictures
    /// command.
    pub(crate) pictures: Option<PicturesAt<'a>>,
}

/// A commit a pull request holds, with what made it.
pub(crate) struct Held<'a> {
    pub(crate) commit: &'a LoggedCommit,
    pub(crate) made: Made,
}

pub(crate) enum Made {
    /// A step commit of this issue, under the plan revision its trailer names.
    Step(Revision),
    /// A step commit of another issue, such as one merged in from its branch.
    OtherIssue,
    /// A commit the step tools did not make.
    Outside,
}

/// The plan revision a step commit's trailer names.
pub(crate) enum Revision {
    /// The commit names none: the issue had no plan revision then.
    None,
    Number(u32),
    /// The comment it names holds no plan revision now: it was deleted, which withdrew it.
    Withdrawn,
}

/// The latest plan revision and whether it is approved.
pub(crate) enum PlanApproval<'a> {
    /// The repository contract wants no approval of its plans.
    NotNeeded {
        number: u32,
    },
    Approved {
        number: u32,
        by: &'a str,
    },
    Unapproved {
        number: u32,
        reason: &'a Unapproved,
    },
}

/// Where the pictures of the change are.
pub(crate) enum PicturesAt<'a> {
    /// In the step report of the last step commit, compared with the base commit; `after` commits
    /// followed it and are not pictured.
    LastStep { commit: &'a CommitSha, after: usize },
    /// No step commit was made, so nothing was pictured.
    NoStep,
}

impl<'a> Held<'a> {
    /// `commits`, newest first as git logs them, oldest first with what made each: the step
    /// commits of `issue` under the plan revisions `revisions` holds, other issues' step commits,
    /// and commits the step tools did not make.
    pub(crate) fn all(
        commits: &'a [LoggedCommit],
        issue: &IssueId,
        revisions: &[PlanRevision],
    ) -> Vec<Self> {
        commits
            .iter()
            .rev()
            .map(|commit| Self {
                commit,
                made: if is_step(commit, issue) {
                    Made::Step(
                        commit
                            .plan_revision
                            .as_ref()
                            .map_or(Revision::None, |comment| {
                                revisions
                                    .iter()
                                    .find(|revision| revision.comment.id.as_ref() == comment)
                                    .map_or(Revision::Withdrawn, |revision| {
                                        Revision::Number(revision.number)
                                    })
                            }),
                    )
                } else if commit.issues.is_empty() {
                    Made::Outside
                } else {
                    Made::OtherIssue
                },
            })
            .collect()
    }
}

impl<'a> PlanApproval<'a> {
    /// Plan revision `number`, as `judged` found it, or needing no approval when nothing judged it.
    pub(crate) fn of(number: u32, judged: Option<&'a Result<Approved, Unapproved>>) -> Self {
        match judged {
            None => Self::NotNeeded { number },
            Some(Ok(approved)) => Self::Approved {
                number,
                by: &approved.by,
            },
            Some(Err(reason)) => Self::Unapproved { number, reason },
        }
    }
}

impl<'a> PicturesAt<'a> {
    /// Where the pictures of `commits`, newest first, are: in the report of `issue`'s newest step
    /// commit.
    pub(crate) fn of(commits: &'a [LoggedCommit], issue: &IssueId) -> Self {
        commits
            .iter()
            .position(|commit| is_step(commit, issue))
            .map_or(Self::NoStep, |after| Self::LastStep {
                commit: &commits[after].sha,
                after,
            })
    }
}

/// Whether `commit` is a step commit of `issue`.
fn is_step(commit: &LoggedCommit, issue: &IssueId) -> bool {
    commit.issues.iter().any(|named| named == issue.as_ref())
}

impl fmt::Display for PullRequestReport<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut asks = vec![format!("<{}>", self.url)];
        if let Some(PlanApproval::Unapproved { number, reason }) = &self.plan {
            asks.push(format!(
                "최신 플랜(리비전 {number})이 승인되지 않았습니다: {}.",
                reason.in_korean()
            ));
        }
        let ask = Ask {
            label: "리뷰",
            items: asks,
        };
        f.write_str(&issue_comment::opening(
            &format!("리뷰를 요청했습니다: {}", self.title),
            Some(&ask),
        ))?;
        writeln!(
            f,
            "- 브랜치: `{}` → `{}`, 커밋 `{}`까지",
            self.issue_branch,
            self.base_branch,
            self.head.short()
        )?;
        match &self.plan {
            None => writeln!(f, "- 플랜: 플랜 리비전이 없습니다.")?,
            Some(PlanApproval::NotNeeded { number }) => writeln!(f, "- 플랜: 리비전 {number}")?,
            Some(PlanApproval::Approved { number, by }) => {
                writeln!(f, "- 플랜: 리비전 {number}, 승인한 사람 {by}")?;
            }
            Some(PlanApproval::Unapproved { number, .. }) => {
                writeln!(f, "- 플랜: 리비전 {number}, 승인되지 않음")?;
            }
        }
        match &self.pictures {
            None => {}
            Some(PicturesAt::NoStep) => {
                writeln!(f, "- 사진: 단계 커밋이 없어 찍은 사진이 없습니다.")?;
            }
            Some(PicturesAt::LastStep { commit, after }) => {
                write!(
                    f,
                    "- 사진: 기준 커밋과의 비교는 마지막 단계 커밋 `{}`의 단계 보고에 있습니다.",
                    commit.short()
                )?;
                if *after > 0 {
                    write!(f, " 그 뒤의 커밋 {after}개는 찍지 않았습니다.")?;
                }
                writeln!(f)?;
            }
        }
        f.write_str("\n#### 커밋\n\n| 커밋 | 제목 | 만든 것 |\n| --- | --- | --- |\n")?;
        for held in self.commits.iter().take(LISTED) {
            let made = match &held.made {
                Made::Step(Revision::Number(number)) => format!("단계, 리비전 {number}"),
                Made::Step(Revision::None) => "단계".to_owned(),
                Made::Step(Revision::Withdrawn) => "단계, 지운 리비전".to_owned(),
                Made::OtherIssue => "다른 이슈의 단계".to_owned(),
                Made::Outside => "단계 도구 밖".to_owned(),
            };
            writeln!(
                f,
                "| `{}` | {} | {made} |",
                held.commit.sha.short(),
                held.commit.subject.replace('|', "\\|")
            )?;
        }
        if let Some(rest) = self
            .commits
            .len()
            .checked_sub(LISTED)
            .filter(|rest| *rest > 0)
        {
            writeln!(f, "\n그 밖에 {rest}개")?;
        }
        f.write_str("\n#### 검사\n\n")?;
        if self.passed.is_empty() {
            writeln!(f, "저장소 계약이 선언한 검사가 없습니다.")?;
        } else {
            f.write_str(&step_report::passed_table(self.passed))?;
        }
        write!(
            f,
            "\n{}",
            marker::block(
                KIND,
                &format!("version={VERSION} url={} head={}", self.url, self.head)
            )
        )
    }
}

/// What the timeline says of the issue's review: the pull request its latest report names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Review {
    NotRequested,
    Requested(PullRequestUrl),
    /// A newer Steprail wrote the latest report, in a form this one does not read.
    Unknown,
}

/// The review `timeline` records: the pull request of the latest report the step tools posted.
pub(crate) fn review(timeline: &[TimelineEntry]) -> Review {
    let mut review = Review::NotRequested;
    for comment in timeline.iter().filter_map(|entry| match entry {
        TimelineEntry::Comment(comment) if !comment.deleted => Some(comment),
        _ => None,
    }) {
        let lines: Vec<&str> = comment.content.lines().collect();
        if let Some(found) = marker::find(&lines, KIND)
            .into_iter()
            .rfind(|found| found.closed)
        {
            review = match (
                marker::field(found.fields, "version"),
                marker::field(found.fields, "url").and_then(PullRequestUrl::parse),
            ) {
                (Some(version), Some(url)) if version == VERSION.to_string() => {
                    Review::Requested(url)
                }
                _ => Review::Unknown,
            };
        }
    }
    review
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use steprail_contract::{Name, RepoContract};
    use steprail_multica::{Actor, AgentId, Comment, CommentId};

    use super::*;
    use crate::plan_revision;

    fn command(run: &str) -> PullRequestCommand {
        RepoContract::parse(&format!(
            "version = 0\n[pull_request]\nrun = '''{run}'''\ntimeout = \"5s\"\n"
        ))
        .unwrap()
        .pull_request
        .unwrap()
    }

    fn request(key: &IssueKey) -> Request<'_> {
        Request {
            title: "Add sign-in",
            body: "Adds the form.\n\nCloses nothing.",
            issue_key: key,
            issue_branch: "steprail/APP-12",
            base_branch: "main",
        }
    }

    #[test]
    fn the_command_reads_the_request_and_its_last_line_is_the_url() {
        let dir = tempfile::tempdir().unwrap();
        let key = IssueKey::from("APP-12");
        let url = open(
            dir.path(),
            &command(
                r#"printf '%s|%s|%s|%s\n' "$STEPRAIL_PULL_REQUEST_TITLE" "$STEPRAIL_ISSUE_KEY" "$STEPRAIL_ISSUE_BRANCH" "$STEPRAIL_BASE_BRANCH" > asked
cp "$STEPRAIL_PULL_REQUEST_BODY_FILE" body
echo 'Creating pull request' >&2
printf 'https://example.com/app/pull/7\n\n'"#,
            ),
            &request(&key),
        )
        .unwrap();
        assert_eq!(url.to_string(), "https://example.com/app/pull/7");
        assert_eq!(
            fs::read_to_string(dir.path().join("asked")).unwrap(),
            "Add sign-in|APP-12|steprail/APP-12|main\n"
        );
        assert_eq!(
            fs::read_to_string(dir.path().join("body")).unwrap(),
            "Adds the form.\n\nCloses nothing."
        );
    }

    #[test]
    fn a_failure_or_a_last_line_that_is_no_url_opens_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let key = IssueKey::from("APP-12");
        let failed = open(
            dir.path(),
            &command("echo 'not logged in' >&2; exit 4"),
            &request(&key),
        )
        .unwrap_err();
        assert!(
            matches!(&failed, Unopened::Failed { output, .. } if output == "not logged in\n"),
            "{failed}"
        );
        for printed in [
            "",
            "opened it",
            "javascript:alert(1)",
            "https://",
            "https:///path",
            "https://example.com/a b",
            "https://example.com/<b>",
        ] {
            let error = open(
                dir.path(),
                &command(&format!("printf '%s\\n' '{printed}'")),
                &request(&key),
            )
            .unwrap_err();
            assert!(
                matches!(error, Unopened::NoUrl { .. }),
                "{printed}: {error}"
            );
        }
    }

    fn logged(sha: &str, subject: &str, issues: &[&str], plan: Option<&str>) -> LoggedCommit {
        LoggedCommit {
            sha: CommitSha::from_hex(&sha.repeat(40)[..40]),
            subject: subject.to_owned(),
            issues: issues.iter().map(|issue| (*issue).to_owned()).collect(),
            plan_revision: plan.map(str::to_owned),
        }
    }

    fn comment(id: &str, content: &str, deleted: bool) -> TimelineEntry {
        let at = "2026-12-03T10:00:00Z".parse().unwrap();
        TimelineEntry::Comment(Comment {
            id: CommentId::from(id),
            author: Actor::Agent(AgentId::from("agent-1")),
            parent: None,
            content: content.to_owned(),
            created_at: at,
            updated_at: at,
            deleted,
        })
    }

    #[test]
    fn the_report_sums_up_the_commits_the_plan_the_pictures_and_the_checks_for_review() {
        let revision = plan_revision::render(
            &plan_revision::Draft {
                number: 2,
                requirements: &plan_revision::Requirements::of(""),
                plan: "1. Add the form.",
                related: &[],
                approval: None,
            },
            None,
        );
        let revisions =
            plan_revision::revisions(&[comment("revision-2", &revision, false)]).unwrap();
        let issue = IssueId::from("issue-9");
        let commits = [
            logged("c", "wip", &[], None),
            logged("b", "Add | form", &["issue-9"], Some("revision-2")),
            logged("a", "Merge APP-7", &["issue-7"], None),
            logged("9", "Start", &["issue-9"], Some("revision-1")),
        ];
        let held = Held::all(&commits, &issue, &revisions);
        let judged = Err(Unapproved::InBacklog { number: 2 });
        let report = PullRequestReport {
            title: "Add sign-in",
            url: &PullRequestUrl::parse("https://example.com/app/pull/7").unwrap(),
            issue_branch: "steprail/APP-12",
            base_branch: "main",
            head: &commits[0].sha,
            passed: &[Passed {
                name: Name::try_from("lint".to_owned()).unwrap(),
                took: Duration::from_secs(3),
            }],
            commits: &held,
            plan: Some(PlanApproval::of(2, Some(&judged))),
            pictures: Some(PicturesAt::of(&commits, &issue)),
        };
        assert_eq!(
            report.to_string(),
            format!(
                "리뷰를 요청했습니다: Add sign-in

> **리뷰**
> - <https://example.com/app/pull/7>
> - 최신 플랜(리비전 2)이 승인되지 않았습니다: backlog에서 승인을 기다립니다.

- 브랜치: `steprail/APP-12` → `main`, 커밋 `cccccccccccc`까지
- 플랜: 리비전 2, 승인되지 않음
- 사진: 기준 커밋과의 비교는 마지막 단계 커밋 `bbbbbbbbbbbb`의 단계 보고에 있습니다. 그 뒤의 커밋 1개는 찍지 않았습니다.

#### 커밋

| 커밋 | 제목 | 만든 것 |
| --- | --- | --- |
| `999999999999` | Start | 단계, 지운 리비전 |
| `aaaaaaaaaaaa` | Merge APP-7 | 다른 이슈의 단계 |
| `bbbbbbbbbbbb` | Add \\| form | 단계, 리비전 2 |
| `cccccccccccc` | wip | 단계 도구 밖 |

#### 검사

| 검사 | 걸린 시간 |
| --- | --- |
| `lint` | 3초 |

```steprail
pull-request version=0 url=https://example.com/app/pull/7 head={}
```
",
                "c".repeat(40)
            )
        );
        assert!(matches!(
            PicturesAt::of(&commits[..1], &issue),
            PicturesAt::NoStep
        ));
    }

    #[test]
    fn the_review_is_the_pull_request_the_latest_report_names() {
        let report = |url: &str, version: u32| {
            format!(
                "리뷰를 요청했습니다: x\n\n{}",
                marker::block(KIND, &format!("version={version} url={url} head=abc"))
            )
        };
        assert_eq!(
            review(&[comment("c0", "Looks good", false)]),
            Review::NotRequested
        );
        let timeline = [
            comment("c1", &report("https://example.com/app/pull/7", 0), false),
            comment("c2", &report("https://example.com/app/pull/8", 0), false),
            comment("c3", &report("https://example.com/app/pull/9", 0), true),
            comment("c4", "Merged, thanks", false),
        ];
        assert_eq!(
            review(&timeline),
            Review::Requested(PullRequestUrl::parse("https://example.com/app/pull/8").unwrap())
        );
        let newer = [comment(
            "c5",
            &report("https://example.com/app/pull/10", 1),
            false,
        )];
        assert_eq!(review(&newer), Review::Unknown);
    }
}
