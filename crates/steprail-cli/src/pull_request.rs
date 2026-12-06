//! The pull request the step tools open, or update, when the agent hands an issue's work over for
//! review: the repository contract's command runs it, and the issue is told where it is.

use std::fmt::{self, Write as _};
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
use crate::requirement_sources::Drift;
use crate::step_report::{self, Pictured};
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
/// brackets.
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

    /// The URL as a Markdown inline link whose text is the URL itself, so a reader sees where it
    /// goes. Multica's web and desktop do not read an autolink in angle brackets and show the
    /// brackets around the link, and its mobile app links no bare URL; an inline link is the one
    /// form all of them show as the link alone. `|`, which no URL may hold, is written `%7C`, so
    /// the link also stands in a table cell.
    pub(crate) fn markdown_link(&self) -> String {
        let url = self.0.replace('|', "%7C");
        let mut text = String::with_capacity(url.len());
        let mut destination = String::with_capacity(url.len());
        for character in url.chars() {
            if matches!(
                character,
                '\\' | '`' | '*' | '_' | '[' | ']' | '~' | '$' | '&'
            ) {
                text.push('\\');
            }
            text.push(character);
            if matches!(character, '\\' | '(' | ')' | '&') {
                destination.push('\\');
            }
            destination.push(character);
        }
        format!("[{text}]({destination})")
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
    Io(io::Error),
    #[error("the pull request command {failed}. Its output:\n{output}")]
    Failed { failed: Failed, output: String },
    #[error(
        "the pull request command exited zero, but the last line of its standard output is {last:?}, not the pull request's http or https URL. Its output:\n{output}"
    )]
    NoUrl { last: String, output: String },
}

impl From<io::Error> for Unopened {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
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
pub(crate) const KIND: &str = "pull-request";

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
    pub(crate) plan: PlanState<'a>,
    /// Where the pictures of the change are, or `None` when the repository declares no pictures
    /// command.
    pub(crate) pictures: Option<PicturesAt<'a>>,
    /// How the requirement sources stood to the latest plan revision, when they no longer matched
    /// it and the contract lets the work be handed over.
    pub(crate) sources: Option<Drift>,
}

/// What the issue's timeline holds for a review summary.
pub(crate) struct Reviewed {
    pub(crate) timeline: Vec<TimelineEntry>,
    pub(crate) revisions: Vec<PlanRevision>,
    /// The latest plan revision's approval, judged when the repository contract wants plans
    /// approved.
    pub(crate) judged: Option<Result<Approved, Unapproved>>,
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
    /// The comment it names holds no plan revision the timeline shows now: it was deleted, its
    /// marker was edited away, or it is past what the timeline returns.
    NotFound,
    /// The issue's plan revisions could not be read.
    Unknown,
}

/// The issue's latest plan revision and whether it is approved.
pub(crate) enum PlanState<'a> {
    /// The issue has no plan revision, and the repository contract wants none approved.
    None,
    /// Its plan revisions could not be read, for the reason given.
    Unknown(&'a str),
    /// The repository contract wants no approval of its plans.
    NotNeeded {
        number: u32,
    },
    Approved {
        number: u32,
        by: &'a str,
    },
    /// `number` is `None` when the contract wants plans approved and the issue has none.
    Unapproved {
        number: Option<u32>,
        reason: &'a Unapproved,
    },
}

/// Where the pictures of the change are.
pub(crate) enum PicturesAt<'a> {
    /// No step commit was made, so nothing was pictured.
    NoStep,
    /// What the step report of the last step commit says, with `after` commits following that
    /// commit, which are not pictured. `base` is the base commit now.
    LastStep {
        commit: &'a CommitSha,
        after: usize,
        pictured: Option<Pictured>,
        base: &'a CommitSha,
    },
}

impl<'a> Held<'a> {
    /// `commits`, newest first as git logs them, oldest first with what made each: the step
    /// commits of `issue` under the plan revisions `revisions` holds, or `None` when they could
    /// not be read, other issues' step commits, and commits the step tools did not make.
    pub(crate) fn all(
        commits: &'a [LoggedCommit],
        issue: &IssueId,
        revisions: Option<&[PlanRevision]>,
    ) -> Vec<Self> {
        commits
            .iter()
            .rev()
            .map(|commit| Self {
                commit,
                made: if is_step(commit, issue) {
                    Made::Step(match (&commit.plan_revision, revisions) {
                        (None, _) => Revision::None,
                        (Some(_), None) => Revision::Unknown,
                        (Some(comment), Some(revisions)) => revisions
                            .iter()
                            .find(|revision| revision.comment.id.as_ref() == comment)
                            .map_or(Revision::NotFound, |revision| {
                                Revision::Number(revision.number)
                            }),
                    })
                } else if commit.issues.is_empty() {
                    Made::Outside
                } else {
                    Made::OtherIssue
                },
            })
            .collect()
    }
}

impl<'a> PlanState<'a> {
    /// The latest plan revision as `reviewed` shows it, or why it could not be read.
    pub(crate) fn of(reviewed: &'a Result<Reviewed, String>) -> Self {
        let Reviewed {
            revisions, judged, ..
        } = match reviewed {
            Ok(reviewed) => reviewed,
            Err(why) => return Self::Unknown(why),
        };
        let number = revisions.last().map(|latest| latest.number);
        match (number, judged) {
            (None, None | Some(Ok(_))) => Self::None,
            (_, Some(Err(reason))) => Self::Unapproved { number, reason },
            (Some(number), None) => Self::NotNeeded { number },
            (Some(number), Some(Ok(approved))) => Self::Approved {
                number,
                by: approved.by(),
            },
        }
    }
}

impl<'a> PicturesAt<'a> {
    /// Where the pictures of `commits`, newest first, are: in the step report of `issue`'s newest
    /// step commit, as `timeline` shows it when it was read, compared with `base`.
    pub(crate) fn of(
        commits: &'a [LoggedCommit],
        issue: &IssueId,
        timeline: Option<&[TimelineEntry]>,
        base: &'a CommitSha,
    ) -> Self {
        commits
            .iter()
            .position(|commit| is_step(commit, issue))
            .map_or(Self::NoStep, |after| {
                let commit = &commits[after].sha;
                Self::LastStep {
                    commit,
                    after,
                    pictured: timeline.map(|timeline| step_report::pictured(timeline, commit)),
                    base,
                }
            })
    }
}

/// Whether `commit` is a step commit of `issue`.
fn is_step(commit: &LoggedCommit, issue: &IssueId) -> bool {
    commit.issues.iter().any(|named| named == issue.as_ref())
}

/// The summary with its commits cut to the longest length.
impl fmt::Display for PullRequestReport<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.listed(f, issue_comment::LIST_LENGTHS[0])
    }
}

impl PullRequestReport<'_> {
    /// The summary as a Multica comment holds it, its commits cut to as many as fit.
    pub(crate) fn fitted(&self) -> String {
        let listed = |most| Listed { report: self, most }.to_string();
        listed(issue_comment::list_length(|most| {
            listed(most).chars().count()
        }))
    }

    /// Writes the summary with at most `most` of its commits, the rest counted.
    fn listed(&self, f: &mut fmt::Formatter<'_>, most: usize) -> fmt::Result {
        let mut asks = vec![self.url.markdown_link()];
        match &self.plan {
            PlanState::Unapproved {
                number: Some(number),
                reason,
            } => asks.push(format!(
                "최신 플랜(리비전 {number})이 승인되지 않았습니다: {}.",
                reason.in_korean()
            )),
            PlanState::Unapproved { number: None, .. } => asks
                .push("저장소 계약이 플랜의 승인을 요구하지만 플랜 리비전이 없습니다.".to_owned()),
            PlanState::Unknown(_) => asks.push(
                "플랜 리비전을 읽지 못해 플랜이 승인되었는지 확인하지 못했습니다.".to_owned(),
            ),
            PlanState::None | PlanState::NotNeeded { .. } | PlanState::Approved { .. } => {}
        }
        if let Some(drift) = self.sources {
            asks.push(format!(
                "{} 이 풀 리퀘스트는 그 리비전의 플랜대로 만든 것입니다.",
                drift.in_korean()
            ));
        }
        let ask = Ask {
            label: "리뷰",
            items: asks,
        };
        f.write_str(&issue_comment::opening(
            &format!("리뷰를 요청했습니다: {}", self.title),
            &[ask],
        ))?;
        writeln!(
            f,
            "- 브랜치: `{}` → `{}`, 커밋 `{}`까지",
            self.issue_branch,
            self.base_branch,
            self.head.short()
        )?;
        match &self.plan {
            PlanState::None => writeln!(f, "- 플랜: 플랜 리비전이 없습니다.")?,
            PlanState::Unknown(why) => writeln!(f, "- 플랜: 읽지 못했습니다({why})")?,
            PlanState::NotNeeded { number } => writeln!(f, "- 플랜: 리비전 {number}")?,
            PlanState::Approved { number, by } => {
                writeln!(f, "- 플랜: 리비전 {number}, 승인한 사람 {by}")?;
            }
            PlanState::Unapproved {
                number: Some(number),
                ..
            } => writeln!(f, "- 플랜: 리비전 {number}, 승인되지 않음")?,
            PlanState::Unapproved { number: None, .. } => {
                writeln!(f, "- 플랜: 플랜 리비전이 없고, 승인이 필요합니다.")?;
            }
        }
        if let Some(pictures) = &self.pictures {
            writeln!(f, "- 사진: {}", pictures_in_korean(pictures))?;
        }
        f.write_str("\n#### 커밋\n\n| 커밋 | 제목 | 만든 것 |\n| --- | --- | --- |\n")?;
        for held in self.commits.iter().take(most) {
            let made = match &held.made {
                Made::Step(Revision::Number(number)) => format!("단계, 리비전 {number}"),
                Made::Step(Revision::None) => "단계".to_owned(),
                Made::Step(Revision::NotFound) => "단계, 리비전을 찾지 못함".to_owned(),
                Made::Step(Revision::Unknown) => "단계, 리비전을 읽지 못함".to_owned(),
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
            .checked_sub(most)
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

/// A review summary with at most `most` of its commits.
struct Listed<'r, 'a> {
    report: &'r PullRequestReport<'a>,
    most: usize,
}

impl fmt::Display for Listed<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.report.listed(f, self.most)
    }
}

/// Where the pictures are, as the review summary says it.
fn pictures_in_korean(pictures: &PicturesAt<'_>) -> String {
    let PicturesAt::LastStep {
        commit,
        after,
        pictured,
        base,
    } = pictures
    else {
        return "단계 커밋이 없어 찍은 사진이 없습니다.".to_owned();
    };
    let commit = commit.short();
    let mut text = match pictured {
        None => format!(
            "이슈의 타임라인을 읽지 못해, 마지막 단계 커밋 `{commit}`의 단계 보고에 사진이 있는지 확인하지 못했습니다."
        ),
        Some(Pictured::NoReport) => {
            format!("마지막 단계 커밋 `{commit}`의 단계 보고를 이슈에서 찾지 못했습니다.")
        }
        Some(Pictured::Unpictured) => format!(
            "마지막 단계 커밋 `{commit}`에서는 사진을 찍지 못했습니다. 그 까닭은 단계 보고에 있습니다."
        ),
        Some(Pictured::NotDeclared) => {
            format!("마지막 단계 커밋(`{commit}`)을 만들 때는 사진 명령이 없었습니다.")
        }
        Some(Pictured::Unreadable) => {
            format!("마지막 단계 커밋 `{commit}`의 단계 보고를 이 Steprail이 읽지 못했습니다.")
        }
        Some(Pictured::Compared { base: then }) if then == *base => {
            format!("기준 커밋과의 비교는 마지막 단계 커밋 `{commit}`의 단계 보고에 있습니다.")
        }
        Some(Pictured::Compared { base: then }) => format!(
            "마지막 단계 커밋 `{commit}`의 단계 보고에 사진 비교가 있지만, 그 비교의 기준 커밋(`{}`)은 지금의 기준 커밋(`{}`)과 다릅니다.",
            then.short(),
            base.short()
        ),
    };
    if *after > 0 {
        let _ = write!(text, " 그 뒤의 커밋 {after}개는 찍지 않았습니다.");
    }
    text
}

/// What the timeline says of the issue's review: the pull request its latest review summary names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Review {
    NotRequested,
    Requested(PullRequestUrl),
    /// The latest review summary's marker is one this Steprail cannot read: a newer form, or
    /// broken.
    Unknown,
}

/// The review `timeline` records: the pull request of the latest review summary on it.
pub(crate) fn review(timeline: &[TimelineEntry]) -> Review {
    let version = VERSION.to_string();
    let mut review = Review::NotRequested;
    for comment in timeline.iter().filter_map(|entry| match entry {
        TimelineEntry::Comment(comment) if !comment.deleted => Some(comment),
        TimelineEntry::Comment(_) | TimelineEntry::StatusChanged(_) => None,
    }) {
        let Some(found) = marker::last(&comment.content, KIND) else {
            continue;
        };
        let url = marker::field(found.fields, "url").and_then(PullRequestUrl::parse);
        review = match (found.closed, marker::field(found.fields, "version"), url) {
            (true, Some(read), Some(url)) if read == version => Review::Requested(url),
            _ => Review::Unknown,
        };
    }
    review
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use steprail_contract::{Name, RepoContract};
    use steprail_multica::{Actor, AgentId, Comment, CommentId};

    use super::*;
    use crate::pictures::PictureComparison;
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

    #[test]
    fn the_url_is_written_as_a_link_showing_itself_whatever_markdown_it_holds() {
        let plain = PullRequestUrl::parse("https://example.com/app/pull/7").unwrap();
        assert_eq!(
            plain.markdown_link(),
            "[https://example.com/app/pull/7](https://example.com/app/pull/7)"
        );
        let marked =
            PullRequestUrl::parse(r"https://example.com/a_b*c/[d]/(e)/f|g?h=1&i=`$~\").unwrap();
        assert_eq!(
            marked.markdown_link(),
            r"[https://example.com/a\_b\*c/\[d\]/(e)/f%7Cg?h=1\&i=\`\$\~\\](https://example.com/a_b*c/[d]/\(e\)/f%7Cg?h=1\&i=`$~\\)"
        );
    }

    fn logged(sha: &str, subject: &str, issues: &[&str], plan: Option<&str>) -> LoggedCommit {
        LoggedCommit {
            sha: CommitSha::from_hex(&sha.repeat(40)[..40]),
            subject: subject.to_owned(),
            issues: issues.iter().map(|issue| (*issue).to_owned()).collect(),
            plan_revision: plan.map(str::to_owned),
            run: None,
            author: "Someone".to_owned(),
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
            resolved: false,
            revision: None,
        })
    }

    fn sha(digit: &str) -> CommitSha {
        CommitSha::from_hex(&digit.repeat(40))
    }

    fn report<'a>(
        commits: &'a [Held<'a>],
        plan: PlanState<'a>,
        pictures: Option<PicturesAt<'a>>,
        head: &'a CommitSha,
        url: &'a PullRequestUrl,
    ) -> String {
        PullRequestReport {
            title: "Add sign-in",
            url,
            issue_branch: "steprail/APP-12",
            base_branch: "main",
            head,
            passed: &[],
            commits,
            plan,
            pictures,
            sources: None,
        }
        .to_string()
    }

    /// A timeline holding plan revision 2 and the step report of `step`, whose pictures were
    /// compared with `base`.
    fn reported(step: &CommitSha, base: &CommitSha) -> Vec<TimelineEntry> {
        let revision = plan_revision::render(
            &plan_revision::Draft {
                key: &IssueKey::from("APP-12"),
                number: 2,
                requirements: &plan_revision::Requirements::of(""),
                sources: None,
                plan: "1. Add the form.",
                related: &[],
                approval: None,
            },
            None,
        );
        let comparison = PictureComparison {
            differ: Vec::new(),
            same: Vec::new(),
        };
        let step_report = step_report::StepReport {
            title: "Add the form",
            summary: "",
            commit: step,
            base,
            branch: "steprail/APP-12",
            plan: None,
            checks: step_report::Checks::NoContract,
            push: step_report::Push::Pushed,
            outside_commits: &[],
            pictures: Some(step_report::Pictures::Compared(&comparison)),
            overlaps: None,
            agent_cli: None,
            sources: None,
        };
        vec![
            comment("revision-2", &revision, false),
            comment("report-1", &step_report.to_string(), false),
        ]
    }

    #[test]
    fn the_report_sums_up_the_commits_the_plan_the_pictures_and_the_checks_for_review() {
        let (step, base_then, base_now) = (sha("b"), sha("1"), sha("2"));
        let timeline = reported(&step, &base_then);
        let reviewed = Ok(Reviewed {
            revisions: plan_revision::revisions(&timeline).unwrap(),
            timeline,
            judged: Some(Err(Unapproved::InBacklog { number: 2 })),
        });
        let issue = IssueId::from("issue-9");
        let commits = [
            logged("c", "wip", &[], None),
            logged("b", "Add | form", &["issue-9"], Some("revision-2")),
            logged("a", "Merge APP-7", &["issue-7"], None),
            logged("9", "Start", &["issue-9"], Some("revision-1")),
        ];
        let read = reviewed.as_ref().ok();
        let held = Held::all(
            &commits,
            &issue,
            read.map(|reviewed| reviewed.revisions.as_slice()),
        );
        let url = PullRequestUrl::parse("https://example.com/app/pull/7").unwrap();
        let passed = [Passed {
            name: Name::try_from("lint".to_owned()).unwrap(),
            took: Duration::from_secs(3),
        }];
        let report = PullRequestReport {
            title: "Add sign-in",
            url: &url,
            issue_branch: "steprail/APP-12",
            base_branch: "main",
            head: &commits[0].sha,
            passed: &passed,
            commits: &held,
            plan: PlanState::of(&reviewed),
            pictures: Some(PicturesAt::of(
                &commits,
                &issue,
                read.map(|reviewed| reviewed.timeline.as_slice()),
                &base_now,
            )),
            sources: None,
        };
        assert_eq!(
            report.to_string(),
            format!(
                "리뷰를 요청했습니다: Add sign-in

> **리뷰**
> - [https://example.com/app/pull/7](https://example.com/app/pull/7)
> - 최신 플랜(리비전 2)이 승인되지 않았습니다: backlog에서 승인을 기다립니다.

- 브랜치: `steprail/APP-12` → `main`, 커밋 `cccccccccccc`까지
- 플랜: 리비전 2, 승인되지 않음
- 사진: 마지막 단계 커밋 `bbbbbbbbbbbb`의 단계 보고에 사진 비교가 있지만, 그 비교의 기준 커밋(`111111111111`)은 지금의 기준 커밋(`222222222222`)과 다릅니다. 그 뒤의 커밋 1개는 찍지 않았습니다.

#### 커밋

| 커밋 | 제목 | 만든 것 |
| --- | --- | --- |
| `999999999999` | Start | 단계, 리비전을 찾지 못함 |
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
        let same_base = report_with_pictures(&commits, &issue, read, &base_then);
        assert!(
            same_base.contains("- 사진: 기준 커밋과의 비교는 마지막 단계 커밋 `bbbbbbbbbbbb`의 단계 보고에 있습니다. 그 뒤의 커밋 1개는 찍지 않았습니다.\n"),
            "{same_base}"
        );
        assert!(matches!(
            PicturesAt::of(&commits[..1], &issue, None, &base_now),
            PicturesAt::NoStep
        ));
    }

    fn report_with_pictures(
        commits: &[LoggedCommit],
        issue: &IssueId,
        read: Option<&Reviewed>,
        base: &CommitSha,
    ) -> String {
        let url = PullRequestUrl::parse("https://example.com/app/pull/7").unwrap();
        report(
            &[],
            PlanState::None,
            Some(PicturesAt::of(
                commits,
                issue,
                read.map(|reviewed| reviewed.timeline.as_slice()),
                base,
            )),
            &commits[0].sha,
            &url,
        )
    }

    #[test]
    fn what_could_not_be_read_or_is_missing_is_said_and_the_pull_request_stands() {
        let issue = IssueId::from("issue-9");
        let commits = [logged(
            "b",
            "Add the form",
            &["issue-9"],
            Some("revision-2"),
        )];
        let unread: Result<Reviewed, String> = Err("the timeline is unreachable".to_owned());
        let held = Held::all(&commits, &issue, None);
        let url = PullRequestUrl::parse("https://example.com/app/pull/7").unwrap();
        let shown = report(
            &held,
            PlanState::of(&unread),
            Some(PicturesAt::of(&commits, &issue, None, &sha("1"))),
            &commits[0].sha,
            &url,
        );
        assert!(
            shown.contains("> - 플랜 리비전을 읽지 못해 플랜이 승인되었는지 확인하지 못했습니다.\n")
                && shown.contains("- 플랜: 읽지 못했습니다(the timeline is unreachable)\n")
                && shown.contains("- 사진: 이슈의 타임라인을 읽지 못해, 마지막 단계 커밋 `bbbbbbbbbbbb`의 단계 보고에 사진이 있는지 확인하지 못했습니다.\n")
                && shown.contains("| Add the form | 단계, 리비전을 읽지 못함 |\n"),
            "{shown}"
        );

        let missing = Ok(Reviewed {
            timeline: Vec::new(),
            revisions: Vec::new(),
            judged: Some(Err(Unapproved::NoRevision)),
        });
        let shown = report(
            &held,
            PlanState::of(&missing),
            Some(PicturesAt::of(&commits, &issue, Some(&[]), &sha("1"))),
            &commits[0].sha,
            &url,
        );
        assert!(
            shown.contains("> - 저장소 계약이 플랜의 승인을 요구하지만 플랜 리비전이 없습니다.\n")
                && shown.contains("- 플랜: 플랜 리비전이 없고, 승인이 필요합니다.\n")
                && shown.contains("- 사진: 마지막 단계 커밋 `bbbbbbbbbbbb`의 단계 보고를 이슈에서 찾지 못했습니다.\n"),
            "{shown}"
        );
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
        let unclosed = [
            comment("c1", &report("https://example.com/app/pull/7", 0), false),
            comment(
                "c6",
                report("https://example.com/app/pull/11", 0).trim_end_matches("```\n"),
                false,
            ),
        ];
        assert_eq!(
            review(&unclosed),
            Review::Unknown,
            "a broken latest summary does not fall back to the one before"
        );
    }
}
