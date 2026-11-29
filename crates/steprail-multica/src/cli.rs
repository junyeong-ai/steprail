use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};

use serde::Deserialize;

use crate::run::{CommentId, IssueId, ProjectId, RunContext, RunId};

/// The daemon's `multica` CLI. It reads the run token, the workspace and the server from the
/// environment the daemon gave the run, so what it writes is recorded as the run's agent.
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
    /// The CLI the daemon gives runs: `MULTICA_CLI_PATH`, which the daemon's brief tells agents to
    /// call, or `multica` on the `PATH` the daemon prepends its own directory to.
    #[must_use]
    pub fn from_env() -> Self {
        let program = std::env::var_os("MULTICA_CLI_PATH")
            .filter(|path| !path.is_empty())
            .map_or_else(|| PathBuf::from("multica"), PathBuf::from);
        Self { program }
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
        let stdout = self.call(&args, None, None)?;
        parse_run_issue(&stdout, &run.run).map_err(|error| error.into_multica(&args))
    }

    /// The project an issue belongs to, if any.
    ///
    /// # Errors
    ///
    /// Returns why the CLI gave no usable answer.
    pub fn issue_project(&self, issue: &IssueId) -> Result<Option<ProjectId>, MulticaError> {
        let args = ["issue", "get", issue.as_ref(), "--output", "json"];
        let stdout = self.call(&args, None, None)?;
        parse_issue_project(&stdout).map_err(|error| error.into_multica(&args))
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
        let stdout = self.call(&args, None, None)?;
        parse_project_resources(&stdout).map_err(|error| error.into_multica(&args))
    }

    /// Checks `repository` out under `workdir` through the daemon, or finds the checkout an earlier
    /// run of the issue left there, and returns its path. What the CLI says about the checkout goes
    /// to stderr.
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
        let stdout = self.call(&args, Some(workdir), None)?;
        match stdout.trim() {
            "" => Err(ParseError("it printed no path".to_owned()).into_multica(&args)),
            path => Ok(workdir.join(path)),
        }
    }

    /// Posts `content` on `issue` as the run's agent, under `reply_to` when the run must answer
    /// there.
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
        let mut args = vec!["issue", "comment", "add", issue.as_ref(), "--content-stdin"];
        if let Some(parent) = reply_to {
            args.extend(["--parent", parent.as_ref()]);
        }
        self.call(&args, None, Some(content)).map(drop)
    }

    fn call(
        &self,
        args: &[&str],
        workdir: Option<&Path>,
        input: Option<&str>,
    ) -> Result<String, MulticaError> {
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
        if !stderr.is_empty() {
            eprintln!("{stderr}");
        }
        String::from_utf8(output.stdout).map_err(|_| MulticaError::Output {
            command: args.join(" "),
            reason: "it is not UTF-8".to_owned(),
        })
    }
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
struct IssueProject {
    project_id: Option<String>,
}

fn parse_issue_project(text: &str) -> Result<Option<ProjectId>, ParseError> {
    let issue: IssueProject = json(text)?;
    Ok(present(issue.project_id).map(ProjectId))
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
    fn an_issue_may_have_no_project() {
        assert_eq!(
            parse_issue_project(r#"{"id": "issue-9", "project_id": "project-3", "title": "x"}"#),
            Ok(Some(ProjectId("project-3".to_owned())))
        );
        assert_eq!(
            parse_issue_project(r#"{"id": "issue-9", "project_id": null}"#),
            Ok(None)
        );
        assert_eq!(parse_issue_project(r#"{"id": "issue-9"}"#), Ok(None));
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
