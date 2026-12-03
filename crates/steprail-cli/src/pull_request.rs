//! The pull request the step tools open, or update, when the agent hands an issue's work over for
//! review: the repository contract's command runs it, and the issue is told where it is.

use std::fmt;
use std::fs;
use std::io::{self, Read, Seek, SeekFrom, Write as _};
use std::path::Path;
use std::process::{Command, Stdio};

use steprail_contract::PullRequestCommand;
use steprail_multica::IssueKey;

use crate::checks::Passed;
use crate::git::CommitSha;
use crate::issue_comment::{self, Ask};
use crate::output;
use crate::step_report;
use crate::timeout::{Failed, run_bounded};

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

/// What the step tools post on the issue once its pull request is opened or updated.
pub(crate) struct PullRequestReport<'a> {
    pub(crate) title: &'a str,
    pub(crate) url: &'a PullRequestUrl,
    pub(crate) issue_branch: &'a str,
    pub(crate) base_branch: &'a str,
    pub(crate) head: &'a CommitSha,
    pub(crate) passed: &'a [Passed],
}

impl fmt::Display for PullRequestReport<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ask = Ask {
            label: "리뷰",
            items: vec![format!("<{}>", self.url)],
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
        f.write_str("\n#### 검사\n\n")?;
        if self.passed.is_empty() {
            writeln!(f, "저장소 계약이 선언한 검사가 없습니다.")
        } else {
            f.write_str(&step_report::passed_table(self.passed))
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use steprail_contract::{Name, RepoContract};

    use super::*;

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
    fn the_report_links_the_pull_request_and_the_commit_it_holds() {
        let report = PullRequestReport {
            title: "Add sign-in",
            url: &PullRequestUrl::parse("https://example.com/app/pull/7").unwrap(),
            issue_branch: "steprail/APP-12",
            base_branch: "main",
            head: &CommitSha::from_hex("0123456789abcdef0123"),
            passed: &[Passed {
                name: Name::try_from("lint".to_owned()).unwrap(),
                took: Duration::from_secs(3),
            }],
        };
        assert_eq!(
            report.to_string(),
            "리뷰를 요청했습니다: Add sign-in\n\n> **리뷰:** <https://example.com/app/pull/7>\n\n- 브랜치: `steprail/APP-12` → `main`, 커밋 `0123456789ab`까지\n\n#### 검사\n\n| 검사 | 걸린 시간 |\n| --- | --- |\n| `lint` | 3초 |\n"
        );
    }
}
