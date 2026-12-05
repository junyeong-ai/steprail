use std::sync::{Arc, Mutex, PoisonError};

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    ErrorData, Implementation, ListResourcesResult, PaginatedRequestParams,
    ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult, Resource,
    ResourceContents, ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;
use steprail_contract::schemas;

use crate::agent_cli::AgentCli;
use crate::step_tools::{InFlightScope, Relating, RepositoryTrailer, StepError, StepTools};

/// What every session is told first: linking it to its issue.
const LINK: &str = "\
1. Link the session to an issue before you change files: open_issue with the issue's key, or \
create_issue once the requirements are clear. A session on the branch an issue records, or in a \
Multica run, is already linked; open_issue without a key reads its issue.";

/// What a session that ends its steps with the step tools is told of them.
const STEPS: &str = "\
2. Before writing the plan, read list_work_in_flight for the other unfinished work of the project \
and the work a blocker ties to this issue. \
Post the plan with post_plan before the first step, and again whenever it changes, naming the issues \
it depends on, conflicts with or duplicates, and in scopes the scopes it will change when the \
repository names scopes, so that other work sees them before they change. When the work needs an answer only another issue's \
people or work can give, ask that issue with ask_issue rather than guessing. When the \
repository requires approval of its plans, no step commits until a member approves the latest \
revision; in a Multica run, end the run once the plan is posted, since the approval starts the next \
run.
3. Work in steps. End each step with finish_step: it runs the repository's checks, and when they \
pass it commits every change, pushes the branch and posts a step report on the issue. When the \
sandbox does not let you run work the repository declares as a host command, such as browser tests \
or a reviewer, run it with run_host_command. In a local \
session, post_plan, finish_step and open_pull_request write nothing while the issue has comments \
this checkout has not read, and return them instead: tell the person what they change, and call \
again once the work still stands.
4. When the plan's last step is finished, hand the work over for review with open_pull_request.
5. Do not commit, push, open a pull request or change the agent CLI's settings yourself, not even \
by asking to run a command outside the sandbox. A commit made outside finish_step carries no \
trailers, and the next step report lists it as made outside the step tools.";

/// What a session is told of the work around its issue when the repository's own tooling makes its
/// commits and pull requests.
const WITHOUT_STEPS: &str = "\
2. Before you plan, read list_work_in_flight for the other unfinished work of the project and the \
work a blocker ties to this issue. When the work needs an answer only another issue's people or \
work can give, ask that issue with ask_issue rather than guessing; the answers come back as this \
issue's new comments, which `steprail new-comments` prints.
3. This repository's own tooling makes its commits and pull requests: follow its instructions for \
them.";

/// What every session is told last: the contracts' formats and what Multica holds for the person.
const AROUND: &str = "\
- The formats of `steprail.toml` and of the picture manifest a pictures command writes are this \
server's resources: read them before writing either.
- In a local session, read what Multica holds for the person beyond this issue with the `multica` \
CLI, which is signed in as them: `multica issue list --assignee-id` with the id `multica user \
profile get` gives for the issues assigned to them, `multica inbox list` for their notifications, \
mentions included; `--help` gives the other filters. Mark notifications read or archive them only \
when the person asks: that changes the inbox the app shows them.";

/// The tools that commit, push, open a pull request or post a plan, which a session is offered
/// only when the step tools make the repository's commits.
const STEP_TOOLS: [&str; 3] = ["post_plan", "finish_step", "open_pull_request"];

/// Which of the step tools a session is offered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Offered {
    /// Every one: the step tools commit, push and open the pull request.
    All,
    /// Those that commit nothing, for a repository whose own tooling makes its commits and pull
    /// requests: linking the session to an issue, the work in flight, and asking other issues.
    WithoutSteps,
}

impl Offered {
    /// What the agent is told first when the session starts.
    fn instructions(self) -> String {
        let (opening, middle) = match self {
            Self::All => (
                "Steprail's step tools record this session's work on a Multica issue: link the session to its issue before you change files, and end each step with finish_step instead of committing yourself.",
                STEPS,
            ),
            Self::WithoutSteps => (
                "Steprail's step tools link this session to a Multica issue and show the work around it.",
                WITHOUT_STEPS,
            ),
        };
        format!("{opening}\n{LINK}\n{middle}\n{AROUND}")
    }
}

/// Where the step tools serve the public contracts' schemas, one resource per schema file.
const CONTRACTS: &str = "steprail://contracts/";

/// What a contract's schema is served as.
const SCHEMA_MIME_TYPE: &str = "application/schema+json";

/// The resource that serves the schema published as `file`.
pub(crate) fn contract_resource(file: &str) -> String {
    format!("{CONTRACTS}{file}")
}

/// The public contracts' schemas, as the resources an agent lists.
fn resources() -> Vec<Resource> {
    schemas()
        .into_iter()
        .map(|contract| {
            let said = |key| contract.schema.get(key).and_then(serde_json::Value::as_str);
            let mut resource =
                Resource::new(contract_resource(&contract.file), contract.file.clone())
                    .with_mime_type(SCHEMA_MIME_TYPE);
            if let Some(title) = said("title") {
                resource = resource.with_title(title);
            }
            if let Some(description) = said("description") {
                resource = resource.with_description(description);
            }
            resource
        })
        .collect()
}

/// The schema the resource `uri` serves.
fn read(uri: &str) -> Result<ReadResourceResult, ErrorData> {
    let contract = schemas()
        .into_iter()
        .find(|contract| contract_resource(&contract.file) == uri)
        .ok_or_else(|| {
            ErrorData::resource_not_found(
                format!("the step tools serve no resource {uri}; list their resources for the ones they serve"),
                None,
            )
        })?;
    let text = contract
        .text()
        .map_err(|error| ErrorData::internal_error(error.to_string(), None))?;
    Ok(ReadResourceResult::new(vec![
        ResourceContents::text(text, uri).with_mime_type(SCHEMA_MIME_TYPE),
    ]))
}

/// The step tools as an MCP server. A call runs on a blocking thread, one at a time, since each
/// moves the one checkout the tools serve.
#[derive(Clone)]
pub(crate) struct Server {
    tools: Arc<Mutex<StepTools>>,
    offered: Offered,
    router: ToolRouter<Self>,
    /// The session Claude Code gave this process, if it gave one.
    claude_code_session: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct CreateIssue {
    /// The issue's title.
    title: String,
    /// The requirements refined in this session, in Markdown: what the work must do and how the
    /// team will know it is done.
    description: String,
    /// The Multica project the issue belongs to: its title, its id, or the start of its id as
    /// `multica project list` shows it. Ask the person when it is not clear which one. A name no
    /// project or several projects answer to is refused with the projects to choose from.
    project: String,
    /// The branch the issue's work goes on, when the repository's own conventions name it, such as
    /// the branch this checkout is already on for the work. Leave it out for `steprail/<issue
    /// key>`. The issue records it the first time a session links to it and keeps it after that,
    /// so give it only when the person or the repository's instructions name one.
    branch: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct RunHostCommand {
    /// The host command's name, as the repository's `steprail.toml` declares it under
    /// `[[host_commands]]`.
    name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct OpenIssue {
    /// The issue's key, such as `APP-12`. Leave it out to read the issue the session is linked to.
    key: Option<String>,
    /// The branch the issue's work goes on, when the repository's own conventions name it, such as
    /// the branch this checkout is already on for the work. Leave it out for `steprail/<issue
    /// key>`. The issue records it the first time a session links to it and keeps it after that,
    /// so give it only when the person or the repository's instructions name one. Local sessions only, with `key`.
    branch: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct AskIssue {
    /// The key of the issue to ask, such as `APP-3`: another issue whose work or people hold the
    /// answer, as `list_work_in_flight` or a scope notice names it.
    key: String,
    /// The question, in Markdown, as that issue's people will read it.
    question: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct ListWorkInFlight {
    /// Whose unfinished work to list. `project`, the default: the other unfinished issues of
    /// the linked issue's project, with the paths their branches changed, and the unfinished issues
    /// outside it that the linked issue waits on or that wait on it. `workspace`: the
    /// unfinished issues of the Multica workspace, with whether their plans are approved, what
    /// they wait on and how their last runs ended, but no paths; it needs no linked issue.
    #[serde(default)]
    scope: InFlightScope,
    /// With `scope: workspace`, the projects to list, each by its title, its id, or the start of
    /// its id as `multica project list` shows it. Leave it empty for every project you can see.
    #[serde(default)]
    projects: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct PostPlan {
    /// The plan for the issue's work, in Markdown: the steps it takes, in order, and how each is
    /// checked.
    plan: String,
    /// The other issues this plan depends on, conflicts with or duplicates, as
    /// `list_work_in_flight` and your reading of their plans show them. Leave it empty when none.
    #[serde(default)]
    related: Vec<Relating>,
    /// The scopes this work plans to change, as the repository names scopes, so that other issues
    /// see them before they are changed. They replace those the issue declared before. Leave it
    /// out to keep those; give none to remove them.
    #[serde(default)]
    scopes: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct OpenPullRequest {
    /// The pull request's title, one line, written as the repository's conventions require.
    title: String,
    /// What the pull request changes and why, in Markdown, for its reviewers: the body the
    /// repository's pull request template or conventions ask for.
    body: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct FinishStep {
    /// The commit subject, one line, written as the repository's commit conventions require.
    title: String,
    /// What the step did and why, for the people following the issue: the commit body and the
    /// step report's text. Never end it with trailer lines: they stay in the body.
    summary: String,
    /// The trailers the repository's commit conventions require, such as `Signed-off-by` or
    /// `Co-authored-by`, in the order they are written after the step tools' own in the message's
    /// last paragraph. Leave it empty when the conventions ask for none.
    #[serde(default)]
    trailers: Vec<RepositoryTrailer>,
}

#[tool_router]
impl Server {
    /// Creates a Multica issue from the requirements refined in this session, assigned to the
    /// person the session works for, and links the session to it on its branch, which the issue
    /// records: `branch` when given, else
    /// `steprail/<issue key>`, made from the current commit when it does not exist; uncommitted
    /// changes come along. A branch that is the base branch, or that an unfinished issue records in
    /// this checkout's repository, is refused before the issue is created. Use it for work that has no issue yet, and `open_issue` for an issue
    /// that exists. Local sessions only. Multica refuses the title when an unfinished top-level
    /// issue of the same project, outside triage, already has it, ignoring case and spacing, and
    /// names that issue: when it is the same work, link the session to it with `open_issue`;
    /// otherwise give the new issue a title that tells the two apart. A title Multica accepts does
    /// not mean no other issue does the same work.
    #[tool]
    async fn create_issue(
        &self,
        Parameters(input): Parameters<CreateIssue>,
    ) -> Result<String, String> {
        self.call(move |tools| {
            tools.create_issue(
                &input.title,
                &input.description,
                &input.project,
                input.branch.as_deref(),
            )
        })
        .await
    }

    /// Asks another issue a question on that issue, for an answer this work needs from that work or
    /// its people. The question asks for answers in its thread, where a person answers as they
    /// always do; a question from a person starts the agent that issue is assigned to. It is
    /// recorded on the linked issue, and its answers come back as the issue's new comments: with the
    /// next `post_plan`, `finish_step` or `open_pull_request` when the session is offered them,
    /// which in a Multica run add the replies to the questions the run asked, and from `steprail
    /// new-comments` in a local session. Asking again with the same words asks nothing twice. Do not wait for
    /// the answer: go on with what does not need it, and tell the person what you asked.
    #[tool]
    async fn ask_issue(&self, Parameters(input): Parameters<AskIssue>) -> Result<String, String> {
        self.call(move |tools| tools.ask_issue(&input.key, &input.question))
            .await
    }

    /// Reads a Multica issue, with its status, description, base branch, latest plan revision and
    /// recent comments, and links the session to it on the branch the issue records, or, when it
    /// records none yet, on `branch` or else `steprail/<issue key>`, which it then records: the one
    /// someone pushed, brought into the local branch, else the local one, else a new one from the
    /// current commit. An issue that records its branch in another repository is refused. Without a
    /// key it reads the issue the session is linked to: the one that records the branch the
    /// checkout is on, in this checkout's repository. In a Multica run, that is the run's issue and
    /// no other. It says whether this session may write the issue's branch: only the issue's
    /// assignee, or a member of the squad it is assigned to, writes it while the issue is
    /// unfinished, and a session that may not still reads, asks and answers.
    #[tool]
    async fn open_issue(&self, Parameters(input): Parameters<OpenIssue>) -> Result<String, String> {
        self.call(move |tools| tools.open_issue(input.key.as_deref(), input.branch.as_deref()))
            .await
    }

    /// Lists the other unfinished issues of the linked issue's Multica project and of any project
    /// that records this checkout's repository, before you write or change the plan: each with its
    /// status, priority, assignee, blockers, latest plan revision, the paths its pushed branch and
    /// its checkout's snapshot changed, the paths this checkout changed too, and the scopes its
    /// snapshot shares with the linked issue's.
    /// Then the unfinished issues outside the project that the linked issue waits on or that wait
    /// on it, which may be another repository's work, with their latest plan revisions.
    /// Read it to find work this plan depends on, conflicts with or duplicates; say so in
    /// `post_plan`. With
    /// `scope: workspace`, it lists the unfinished work across projects instead, for a person who
    /// asks what is waiting on someone: the plans not approved, the runs that stopped and the
    /// issues waiting on others.
    #[tool]
    async fn list_work_in_flight(
        &self,
        Parameters(input): Parameters<ListWorkInFlight>,
    ) -> Result<String, String> {
        self.call(move |tools| tools.work_in_flight(input.scope, &input.projects))
            .await
    }

    /// Posts the plan as the issue's next plan revision, a comment that shows what changed from the
    /// revision before and the issues it relates to. A relation the revision before did not name is
    /// recorded in Multica: this issue is made to wait on an issue it depends on, so no run of it
    /// starts until that one is finished, and an issue it conflicts with or duplicates is told in a
    /// comment. A duplicate is left open: the revision tells people how to close this issue as
    /// one if they find the work is the same. When
    /// the repository requires approval of its plans, it also moves the issue to backlog: a member
    /// approves the revision by moving the issue out of backlog, and until then `finish_step`
    /// commits nothing. The same plan posted again posts no revision: it finishes the relations
    /// and the move to backlog that posting the latest revision left, and is refused when nothing
    /// was left. In a local session, a plan that needs no approval moves the issue to
    /// `in_progress`, as Multica tells a run's agent to when its work starts. `scopes` become the
    /// issue's planned scopes, which other issues' work in flight and scope notices show apart
    /// from the scopes work changed; they are not part of the revision or its approval, and the
    /// same plan posted again with other scopes declares those alone. The answer names the other
    /// unfinished issues that name the same scopes.
    #[tool]
    async fn post_plan(&self, Parameters(input): Parameters<PostPlan>) -> Result<String, String> {
        self.call_at_step_boundary(move |tools| {
            tools.post_plan(&input.plan, &input.related, input.scopes.as_deref())
        })
        .await
    }

    /// Ends a step. Runs the checks the repository declares in `steprail.toml` at the base commit;
    /// when every one passes, commits every change with the issue's trailers through the
    /// repository's hooks, pushes the branch and posts a step report on the issue. When the
    /// repository declares a pictures command, the report shows the pictures of the base commit and
    /// the step commit that differ; pictures that cannot be taken leave the step standing. When a check
    /// fails nothing is committed: fix what its output says and call it again. When a step was
    /// committed but its push or its report did not go through, call it again before changing any
    /// file: with nothing changed, it pushes what the remote lacks and posts the step reports the
    /// issue lacks. When another writer pushed the branch first, nothing is pushed until the
    /// checks pass on their commits and yours together: the answer says what came in and what to
    /// do. Call it at the end of each step instead of committing yourself. Trailers the
    /// repository's commit conventions require go in `trailers`, never in the summary. In a local
    /// session, a committed step moves the issue to `in_progress`, back from `in_review` too.
    #[tool]
    async fn finish_step(
        &self,
        Parameters(input): Parameters<FinishStep>,
        context: RequestContext<RoleServer>,
    ) -> Result<String, String> {
        let agent_cli = AgentCli::of(
            context.client_info().as_ref(),
            self.claude_code_session.as_deref(),
        );
        self.call_at_step_boundary(move |tools| {
            tools.finish_step(
                &input.title,
                &input.summary,
                &input.trailers,
                agent_cli.as_ref(),
            )
        })
        .await
    }

    /// Hands the issue's work over for review once its last step is finished, and again after
    /// steps made for the review. Runs every check the repository declares, including those it
    /// runs only before a pull request, pushes the branch and runs the repository's pull request
    /// command, which opens the branch's pull request or updates the open one, then posts a review
    /// summary on the issue: the URL, the commits with the plan revision each step was made under,
    /// the plan's approval and the checks. When a check fails, nothing is opened: fix what its
    /// output says, finish a step and call it again. When another writer pushed the branch first,
    /// nothing is pushed until the checks pass on their commits and yours together: the answer
    /// says what came in and what to do. Call it instead of opening a pull request
    /// yourself. In a local session, it then moves the issue to `in_review`. The step tools never
    /// move an issue out of backlog, out of a finished status or in a project that follows a
    /// workflow of its own, and no move starts a run.
    #[tool]
    async fn open_pull_request(
        &self,
        Parameters(input): Parameters<OpenPullRequest>,
    ) -> Result<String, String> {
        self.call_at_step_boundary(move |tools| tools.open_pull_request(&input.title, &input.body))
            .await
    }

    /// Runs one of the host commands the repository declares in `steprail.toml` at the base
    /// commit, by name, at the checkout's root outside any sandbox, and returns how it ended with
    /// the end of its output. Use it for work the sandbox does not let you do, such as browser
    /// tests or a reviewer that is itself an agent CLI. It runs the checkout as it stands, takes no
    /// arguments and commits nothing; an undeclared name is refused with the names declared.
    #[tool]
    async fn run_host_command(
        &self,
        Parameters(input): Parameters<RunHostCommand>,
    ) -> Result<String, String> {
        self.call(move |tools| tools.run_host_command(&input.name))
            .await
    }
}

impl Server {
    /// The step tools for `tools`, those `offered`, with `claude_code_session`, what this process
    /// was given in `CLAUDE_CODE_SESSION_ID`.
    pub(crate) fn new(
        tools: StepTools,
        offered: Offered,
        claude_code_session: Option<String>,
    ) -> Self {
        let mut router = Self::tool_router();
        if offered == Offered::WithoutSteps {
            for name in STEP_TOOLS {
                router.remove_route(name);
            }
        }
        Self {
            tools: Arc::new(Mutex::new(tools)),
            offered,
            router,
            claude_code_session,
        }
    }

    async fn call(
        &self,
        work: impl FnOnce(&StepTools) -> Result<String, StepError> + Send + 'static,
    ) -> Result<String, String> {
        self.blocking(move |tools| work(tools).map_err(|error| error.to_string()))
            .await
    }

    /// Calls a tool that reports the issue's work at a step boundary, with what
    /// `StepTools::at_step_boundary` adds to what it says.
    async fn call_at_step_boundary(
        &self,
        tool: impl FnOnce(&StepTools) -> Result<String, StepError> + Send + 'static,
    ) -> Result<String, String> {
        self.blocking(move |tools| tools.at_step_boundary(tool))
            .await
    }

    async fn blocking(
        &self,
        work: impl FnOnce(&StepTools) -> Result<String, String> + Send + 'static,
    ) -> Result<String, String> {
        let tools = Arc::clone(&self.tools);
        tokio::task::spawn_blocking(move || {
            let tools = tools.lock().unwrap_or_else(PoisonError::into_inner);
            work(&tools)
        })
        .await
        .map_err(|error| format!("the step tool stopped before it finished: {error}"))?
    }
}

#[tool_handler(router = self.router)]
#[expect(
    clippy::unused_async_trait_impl,
    reason = "rmcp's tool_handler writes the trait's async methods"
)]
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .build(),
        )
        .with_server_info(Implementation::new("steprail", env!("CARGO_PKG_VERSION")))
        .with_instructions(self.offered.instructions())
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        Ok(ListResourcesResult::with_all_items(resources()))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        read(&request.uri).map(Into::into)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use steprail_multica::Multica;

    use super::*;
    use crate::git::Git;

    fn offered(offered: Offered) -> (Vec<String>, String) {
        let root = tempfile::tempdir().unwrap();
        let initialized = Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(root.path())
            .status()
            .unwrap();
        assert!(initialized.success());
        let tools = StepTools::new(
            Git::discover(root.path()).unwrap(),
            Multica::new("/nonexistent/multica"),
            None,
        );
        let server = Server::new(tools, offered, None);
        let mut names: Vec<String> = server
            .router
            .list_all()
            .into_iter()
            .map(|tool| tool.name.to_string())
            .collect();
        names.sort();
        (names, offered.instructions())
    }

    #[test]
    fn a_session_without_steps_is_offered_and_told_only_the_tools_that_commit_nothing() {
        let (all, told) = offered(Offered::All);
        assert_eq!(
            all,
            [
                "ask_issue",
                "create_issue",
                "finish_step",
                "list_work_in_flight",
                "open_issue",
                "open_pull_request",
                "post_plan",
                "run_host_command"
            ]
        );
        assert!(told.contains("end each step with finish_step"));

        let (without, told) = offered(Offered::WithoutSteps);
        assert_eq!(
            without,
            [
                "ask_issue",
                "create_issue",
                "list_work_in_flight",
                "open_issue",
                "run_host_command"
            ]
        );
        for step_tool in STEP_TOOLS {
            assert!(!told.contains(step_tool), "{step_tool}: {told}");
        }
        assert!(told.contains("This repository's own tooling makes its commits and pull requests"));
    }

    #[test]
    fn each_contract_schema_is_a_resource_that_reads_as_its_file_under_contracts() {
        let contracts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts");
        let listed = resources();
        assert_eq!(listed.len(), schemas().len());
        for resource in &listed {
            let read = read(&resource.uri).unwrap();
            let [ResourceContents::TextResourceContents { text, .. }] = read.contents.as_slice()
            else {
                panic!("{} did not read as one text", resource.uri);
            };
            let file = std::fs::read_to_string(contracts.join(&resource.name)).unwrap();
            assert_eq!(text, &file, "{}", resource.uri);
        }
        let toml = listed
            .iter()
            .find(|resource| resource.uri == "steprail://contracts/steprail-toml.v0.schema.json")
            .unwrap();
        assert_eq!(toml.title.as_deref(), Some("steprail.toml"));
        assert!(read("steprail://contracts/steprail-toml.v9.schema.json").is_err());
    }
}
