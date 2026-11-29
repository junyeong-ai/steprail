use std::io::Write;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

use serde::Deserialize;

use crate::ids::{CommentId, IssueId, IssueKey, ProjectId, RunId};
use crate::run::RunContext;

/// The `multica` CLI, signed in as its environment says. In a run it reads the run token, the
/// workspace and the server the daemon gave the run, so what it writes is recorded as the run's
/// agent; in a local session it uses the person's own sign-in.
#[derive(Debug, Clone)]
pub struct Multica {
    program: PathBuf,
}

/// The issue a run works on, and the comment that started it, if one did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunIssue {
    /// The issue.
    pub issue: IssueId,
    /// The comment that started the run. A reply of the run goes under it, since Multica refuses
    /// a top-level comment from a run a comment started.
    pub trigger_comment: Option<CommentId>,
}

/// An issue, as much of it as Steprail reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    /// Its id, which never changes.
    pub id: IssueId,
    /// Its key.
    pub key: IssueKey,
    /// Its title.
    pub title: String,
    /// Its description, in Markdown. Empty when it has none.
    pub description: String,
    /// The status it is in.
    pub status: String,
    /// The project it belongs to, if any.
    pub project: Option<ProjectId>,
}

/// Who did something Multica records, as its `actor_type` or `author_type` says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActorType {
    /// A person.
    Member,
    /// A Multica agent, through a run token.
    Agent,
    /// Multica itself, such as an automation.
    System,
    /// A kind this Steprail does not know, by its name.
    Other(String),
}

/// A comment on an issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    /// Its id.
    pub id: CommentId,
    /// Who wrote it.
    pub author: ActorType,
    /// The comment it replies to, if it is a reply.
    pub parent: Option<CommentId>,
    /// What it says, in Markdown.
    pub content: String,
    /// When it was written.
    pub created_at: jiff::Timestamp,
}

/// Something a project lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectResource {
    /// A git repository (`github_repo`).
    Repository(Repository),
    /// A directory on a person's machine, which runs work in place (`local_directory`).
    LocalDirectory,
    /// A kind this Steprail does not know, by its name.
    Other(String),
}

/// A git repository a project lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repository {
    /// Its clone URL.
    pub url: String,
    /// The branch, tag or commit the project checks out instead of the remote's default branch.
    pub pinned_ref: Option<String>,
}

/// Why a `multica` call gave no answer Steprail can use.
#[derive(Debug, thiserror::Error)]
pub enum MulticaError {
    /// The CLI could not be started.
    #[error("cannot start `{program}`: {source}")]
    Spawn {
        /// The program.
        program: String,
        /// Why.
        source: std::io::Error,
    },
    /// The CLI ran and failed.
    #[error("`multica {command}` failed ({status}): {stderr}")]
    Failed {
        /// The subcommand and its arguments.
        command: String,
        /// How it exited.
        status: ExitStatus,
        /// What it wrote to stderr.
        stderr: String,
    },
    /// The CLI's output is not the shape this Steprail reads.
    #[error("`multica {command}` printed what this Steprail cannot read: {reason}")]
    Output {
        /// The subcommand and its arguments.
        command: String,
        /// What did not fit.
        reason: String,
    },
    /// The run is not among the runs the CLI lists for its agent.
    #[error("run {run} is not among the latest runs `multica agent tasks` lists for its agent")]
    RunNotListed {
        /// The run.
        run: RunId,
    },
}

/// How many of an agent's latest runs one listing asks for, the most the CLI allows. A running run
/// is among them.
const LISTED_RUNS: &str = "200";

impl Multica {
    /// `MULTICA_CLI_PATH` when it is set, as the daemon sets it for a run, or else `multica` on the
    /// `PATH`.
    #[must_use]
    pub fn from_env() -> Self {
        let program = std::env::var_os("MULTICA_CLI_PATH")
            .filter(|path| !path.is_empty())
            .map_or_else(|| PathBuf::from("multica"), PathBuf::from);
        Self { program }
    }

    /// The CLI at `program`.
    #[must_use]
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
        }
    }

    /// The issue the run works on, or `None` for a run with no issue, such as a chat.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer, or that it does not list the run.
    pub fn run_issue(&self, run: &RunContext) -> Result<Option<RunIssue>, MulticaError> {
        let args = [
            "agent",
            "tasks",
            run.agent.as_ref(),
            "--output",
            "json",
            "--limit",
            LISTED_RUNS,
        ];
        let stdout = self.call(&args, None, None)?.stdout;
        parse_run_issue(&stdout, &run.run).map_err(|error| error.into_multica(&args))
    }

    /// The issue `reference` names: its key, such as `APP-12`, or its id.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn issue(&self, reference: &str) -> Result<Issue, MulticaError> {
        let args = ["issue", "get", reference, "--output", "json"];
        let stdout = self.call(&args, None, None)?.stdout;
        parse_issue(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// Creates an issue in `project`, given by its id or a prefix of it, as
    /// `multica issue create --project` takes it.
    ///
    /// # Errors
    ///
    /// Returns why the CLI did not create it.
    pub fn create_issue(
        &self,
        title: &str,
        description: &str,
        project: &str,
    ) -> Result<Issue, MulticaError> {
        let args = [
            "issue",
            "create",
            "--title",
            title,
            "--description-stdin",
            "--project",
            project,
            "--output",
            "json",
        ];
        let stdout = self.call(&args, None, Some(description))?.stdout;
        parse_issue(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// The comments of the `threads` most recently active threads on `issue`, each thread whole
    /// except that Multica folds a resolved one to its first and last comments.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn recent_comments(
        &self,
        issue: &IssueId,
        threads: NonZeroU32,
    ) -> Result<Vec<Comment>, MulticaError> {
        let threads = threads.to_string();
        let args = [
            "issue",
            "comment",
            "list",
            issue.as_ref(),
            "--output",
            "json",
            "--recent",
            threads.as_str(),
        ];
        let stdout = self.call(&args, None, None)?.stdout;
        parse_comments(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// What a project lists, in its order.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn project_resources(
        &self,
        project: &ProjectId,
    ) -> Result<Vec<ProjectResource>, MulticaError> {
        let args = [
            "project",
            "resource",
            "list",
            project.as_ref(),
            "--output",
            "json",
        ];
        let stdout = self.call(&args, None, None)?.stdout;
        parse_project_resources(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// Checks `repository` out under `workdir` through the daemon, or finds the checkout an earlier
    /// run of the issue left there, and returns its path. What the CLI says about the checkout, such
    /// as its branch, goes to stderr.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn checkout(
        &self,
        workdir: &Path,
        repository: &Repository,
    ) -> Result<PathBuf, MulticaError> {
        let mut args = vec!["repo", "checkout", repository.url.as_str()];
        if let Some(pinned) = &repository.pinned_ref {
            args.extend(["--ref", pinned.as_str()]);
        }
        let answer = self.call(&args, Some(workdir), None)?;
        if !answer.stderr.is_empty() {
            eprintln!("{}", answer.stderr);
        }
        match answer.stdout.trim() {
            "" => Err(ParseError("it printed no path".to_owned()).into_multica(&args)),
            path => Ok(workdir.join(path)),
        }
    }

    /// Posts `content` on `issue`, under `reply_to` when it answers that comment.
    ///
    /// # Errors
    ///
    /// Returns why the CLI did not post it.
    pub fn comment(
        &self,
        issue: &IssueId,
        reply_to: Option<&CommentId>,
        content: &str,
    ) -> Result<(), MulticaError> {
        self.post_comment(issue, reply_to, content, None)
    }

    /// Posts `content` on `issue` with `files` attached, each a path relative to `dir`, since the
    /// CLI attaches only files inside the folder it runs in. A link in `content` to one of those
    /// paths, such as `![before](./before/1.png)`, shows the uploaded file in its place.
    ///
    /// # Errors
    ///
    /// Returns why the CLI did not post it.
    pub fn comment_attaching(
        &self,
        issue: &IssueId,
        reply_to: Option<&CommentId>,
        content: &str,
        dir: &Path,
        files: &[String],
    ) -> Result<(), MulticaError> {
        self.post_comment(issue, reply_to, content, Some((dir, files)))
    }

    fn post_comment(
        &self,
        issue: &IssueId,
        reply_to: Option<&CommentId>,
        content: &str,
        attached: Option<(&Path, &[String])>,
    ) -> Result<(), MulticaError> {
        let mut args = vec!["issue", "comment", "add", issue.as_ref(), "--content-stdin"];
        if let Some(parent) = reply_to {
            args.extend(["--parent", parent.as_ref()]);
        }
        let dir = attached.map(|(dir, files)| {
            for file in files {
                args.extend(["--attachment", file.as_str()]);
            }
            dir
        });
        self.call(&args, dir, Some(content)).map(drop)
    }

    /// Runs the CLI with `args`. What a call that succeeds writes to stderr is returned, not
    /// printed: most of it, such as a pagination hint, says nothing to whoever reads Steprail's
    /// stderr.
    fn call(
        &self,
        args: &[&str],
        workdir: Option<&Path>,
        input: Option<&str>,
    ) -> Result<Answer, MulticaError> {
        let mut command = Command::new(&self.program);
        command
            .args(args)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(workdir) = workdir {
            command.current_dir(workdir);
        }
        let spawn_error = |source| MulticaError::Spawn {
            program: self.program.display().to_string(),
            source,
        };
        let mut child = command.spawn().map_err(spawn_error)?;
        if let Some(input) = input {
            let mut stdin = child.stdin.take().expect("stdin was piped above");
            stdin.write_all(input.as_bytes()).map_err(spawn_error)?;
        }
        let output = child.wait_with_output().map_err(spawn_error)?;
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        if !output.status.success() {
            return Err(MulticaError::Failed {
                command: args.join(" "),
                status: output.status,
                stderr,
            });
        }
        let stdout = String::from_utf8(output.stdout).map_err(|_| MulticaError::Output {
            command: args.join(" "),
            reason: "it is not UTF-8".to_owned(),
        })?;
        Ok(Answer { stdout, stderr })
    }
}

/// What a call that succeeded printed.
struct Answer {
    stdout: String,
    stderr: String,
}

/// Why an answer did not parse, before it is tied to the command that printed it.
#[derive(Debug, PartialEq, Eq)]
struct ParseError(String);

enum RunIssueError {
    Parse(ParseError),
    NotListed(RunId),
}

impl ParseError {
    fn into_multica(self, args: &[&str]) -> MulticaError {
        MulticaError::Output {
            command: args.join(" "),
            reason: self.0,
        }
    }
}

impl RunIssueError {
    fn into_multica(self, args: &[&str]) -> MulticaError {
        match self {
            Self::Parse(error) => error.into_multica(args),
            Self::NotListed(run) => MulticaError::RunNotListed { run },
        }
    }
}

fn json<T: serde::de::DeserializeOwned>(text: &str) -> Result<T, ParseError> {
    serde_json::from_str(text).map_err(|error| ParseError(error.to_string()))
}

fn present(value: Option<String>) -> Option<String> {
    value.filter(|value| !value.trim().is_empty())
}

#[derive(Deserialize)]
struct ListedRun {
    id: String,
    issue_id: Option<String>,
    trigger_comment_id: Option<String>,
}

fn parse_run_issue(text: &str, run: &RunId) -> Result<Option<RunIssue>, RunIssueError> {
    let runs: Vec<ListedRun> = json(text).map_err(RunIssueError::Parse)?;
    let listed = runs
        .into_iter()
        .find(|listed| listed.id == run.as_ref())
        .ok_or_else(|| RunIssueError::NotListed(run.clone()))?;
    Ok(present(listed.issue_id).map(|issue| RunIssue {
        issue: IssueId(issue),
        trigger_comment: present(listed.trigger_comment_id).map(CommentId),
    }))
}

#[derive(Deserialize)]
struct ListedIssue {
    id: String,
    identifier: String,
    title: String,
    description: Option<String>,
    status: String,
    project_id: Option<String>,
}

fn parse_issue(text: &str) -> Result<Issue, ParseError> {
    let issue: ListedIssue = json(text)?;
    let (Some(id), Some(key)) = (present(Some(issue.id)), present(Some(issue.identifier))) else {
        return Err(ParseError(
            "the issue has a blank `id` or `identifier`".to_owned(),
        ));
    };
    Ok(Issue {
        id: IssueId(id),
        key: IssueKey(key),
        title: issue.title,
        description: issue.description.unwrap_or_default(),
        status: issue.status,
        project: present(issue.project_id).map(ProjectId),
    })
}

impl ActorType {
    fn from_name(name: &str) -> Self {
        match name {
            "member" => Self::Member,
            "agent" => Self::Agent,
            "system" => Self::System,
            other => Self::Other(other.to_owned()),
        }
    }
}

#[derive(Deserialize)]
struct ListedComment {
    id: String,
    author_type: String,
    parent_id: Option<String>,
    content: String,
    created_at: String,
}

fn parse_comments(text: &str) -> Result<Vec<Comment>, ParseError> {
    let comments: Vec<ListedComment> = json(text)?;
    comments
        .into_iter()
        .map(|comment| {
            let created_at = comment.created_at.parse().map_err(|error| {
                ParseError(format!(
                    "comment {} has `created_at` {:?}, which is not a time: {error}",
                    comment.id, comment.created_at
                ))
            })?;
            Ok(Comment {
                id: CommentId(comment.id),
                author: ActorType::from_name(&comment.author_type),
                parent: present(comment.parent_id).map(CommentId),
                content: comment.content,
                created_at,
            })
        })
        .collect()
}

#[derive(Deserialize)]
struct ListedResource {
    resource_type: String,
    #[serde(default)]
    resource_ref: serde_json::Value,
}

#[derive(Deserialize)]
struct RepositoryRef {
    url: Option<String>,
    #[serde(rename = "ref")]
    pinned_ref: Option<String>,
}

fn parse_project_resources(text: &str) -> Result<Vec<ProjectResource>, ParseError> {
    let listed: Vec<ListedResource> = json(text)?;
    listed
        .into_iter()
        .map(|resource| match resource.resource_type.as_str() {
            "github_repo" => {
                let reference: RepositoryRef = serde_json::from_value(resource.resource_ref)
                    .map_err(|error| ParseError(format!("a `github_repo` resource: {error}")))?;
                let url = present(reference.url).ok_or_else(|| {
                    ParseError("a `github_repo` resource has no `url`".to_owned())
                })?;
                Ok(ProjectResource::Repository(Repository {
                    url: url.trim().to_owned(),
                    pinned_ref: present(reference.pinned_ref)
                        .map(|pinned| pinned.trim().to_owned()),
                }))
            }
            "local_directory" => Ok(ProjectResource::LocalDirectory),
            other => Ok(ProjectResource::Other(other.to_owned())),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(id: &str) -> RunId {
        RunId(id.to_owned())
    }

    #[test]
    fn the_run_is_found_among_its_agent_runs() {
        let listing = r#"[
            {"id": "run-2", "issue_id": "issue-9", "status": "running", "trigger_comment_id": "comment-4", "attempt": 1},
            {"id": "run-1", "issue_id": "issue-8", "status": "completed"},
            {"id": "run-0", "issue_id": "", "status": "completed"}
        ]"#;
        assert_eq!(
            parse_run_issue(listing, &run("run-2")).ok(),
            Some(Some(RunIssue {
                issue: IssueId("issue-9".to_owned()),
                trigger_comment: Some(CommentId("comment-4".to_owned())),
            }))
        );
        assert_eq!(
            parse_run_issue(listing, &run("run-1")).ok(),
            Some(Some(RunIssue {
                issue: IssueId("issue-8".to_owned()),
                trigger_comment: None,
            }))
        );
        assert_eq!(parse_run_issue(listing, &run("run-0")).ok(), Some(None));
        assert!(matches!(
            parse_run_issue(listing, &run("run-7")),
            Err(RunIssueError::NotListed(missing)) if missing == run("run-7")
        ));
        assert!(matches!(
            parse_run_issue(r#"{"runs": []}"#, &run("run-2")),
            Err(RunIssueError::Parse(_))
        ));
    }

    #[test]
    fn an_issue_reads_with_or_without_a_project() {
        let issue = r#"{"id": "issue-9", "identifier": "APP-12", "number": 12, "title": "Sign-in", "description": "Steps", "status": "todo", "project_id": "project-3", "priority": "none"}"#;
        assert_eq!(
            parse_issue(issue),
            Ok(Issue {
                id: IssueId("issue-9".to_owned()),
                key: IssueKey("APP-12".to_owned()),
                title: "Sign-in".to_owned(),
                description: "Steps".to_owned(),
                status: "todo".to_owned(),
                project: Some(ProjectId("project-3".to_owned())),
            })
        );
        let bare = r#"{"id": "issue-9", "identifier": "APP-12", "title": "Sign-in", "description": null, "status": "todo", "project_id": null}"#;
        let parsed = parse_issue(bare).unwrap();
        assert_eq!((parsed.description.as_str(), parsed.project), ("", None));
        for blank in [
            r#"{"id": " ", "identifier": "APP-12", "title": "x", "status": "todo"}"#,
            r#"{"id": "issue-9", "identifier": "", "title": "x", "status": "todo"}"#,
        ] {
            assert_eq!(
                parse_issue(blank),
                Err(ParseError(
                    "the issue has a blank `id` or `identifier`".to_owned()
                ))
            );
        }
    }

    #[test]
    fn comments_keep_who_wrote_them_and_what_they_reply_to() {
        let listing = r#"[
            {"id": "c1", "issue_id": "issue-9", "author_type": "member", "author_id": "m1", "content": "Please add tests", "type": "comment", "parent_id": null, "created_at": "2026-11-29T10:00:00+09:00"},
            {"id": "c2", "issue_id": "issue-9", "author_type": "agent", "author_id": "a1", "content": "Done", "parent_id": "c1", "created_at": "2026-11-29T11:00:00Z"},
            {"id": "c3", "issue_id": "issue-9", "author_type": "bot", "author_id": "b1", "content": "?", "created_at": "2026-11-29T12:00:00Z"}
        ]"#;
        let comments = parse_comments(listing).unwrap();
        let read: Vec<(&ActorType, Option<&str>, String)> = comments
            .iter()
            .map(|comment| {
                (
                    &comment.author,
                    comment.parent.as_ref().map(AsRef::as_ref),
                    comment.created_at.to_string(),
                )
            })
            .collect();
        assert_eq!(
            read,
            [
                (&ActorType::Member, None, "2026-11-29T01:00:00Z".to_owned()),
                (
                    &ActorType::Agent,
                    Some("c1"),
                    "2026-11-29T11:00:00Z".to_owned()
                ),
                (
                    &ActorType::Other("bot".to_owned()),
                    None,
                    "2026-11-29T12:00:00Z".to_owned()
                ),
            ]
        );
    }

    #[test]
    fn a_comment_without_a_time_is_refused() {
        let error = parse_comments(
            r#"[{"id": "c1", "author_type": "member", "content": "x", "created_at": ""}]"#,
        )
        .unwrap_err();
        assert!(
            error.0.starts_with("comment c1 has `created_at` \"\""),
            "{error:?}"
        );
    }

    #[test]
    fn resources_are_told_apart_by_kind() {
        let listing = r#"[
            {"id": "r1", "resource_type": "github_repo", "resource_ref": {"url": " https://git.example.com/app.git ", "default_branch_hint": "main"}, "position": 0},
            {"id": "r2", "resource_type": "github_repo", "resource_ref": {"url": "git@git.example.com:infra.git", "ref": "release"}},
            {"id": "r3", "resource_type": "local_directory", "resource_ref": {"path": "/Users/someone/app"}},
            {"id": "r4", "resource_type": "notion_page", "resource_ref": {"page": "x"}}
        ]"#;
        assert_eq!(
            parse_project_resources(listing),
            Ok(vec![
                ProjectResource::Repository(Repository {
                    url: "https://git.example.com/app.git".to_owned(),
                    pinned_ref: None,
                }),
                ProjectResource::Repository(Repository {
                    url: "git@git.example.com:infra.git".to_owned(),
                    pinned_ref: Some("release".to_owned()),
                }),
                ProjectResource::LocalDirectory,
                ProjectResource::Other("notion_page".to_owned()),
            ])
        );
    }

    #[test]
    fn a_repository_without_a_url_is_refused() {
        let error = parse_project_resources(
            r#"[{"resource_type": "github_repo", "resource_ref": {"url": " "}}]"#,
        )
        .unwrap_err();
        assert_eq!(
            error,
            ParseError("a `github_repo` resource has no `url`".to_owned())
        );
    }
}
