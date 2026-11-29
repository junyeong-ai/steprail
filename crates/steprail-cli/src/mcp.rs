use std::sync::{Arc, Mutex, PoisonError};

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{Implementation, ServerCapabilities, ServerConfig};
use rmcp::{ServerHandler, tool, tool_handler, tool_router};
use schemars::JsonSchema;
use serde::Deserialize;

use crate::step_tools::{StepError, StepTools};

/// What the agent CLI reads first: the order the step tools expect.
const INSTRUCTIONS: &str = "\
Steprail's step tools link this session to a Multica issue, where the team follows the work, and \
record each step of the work there.
1. Link the session to an issue before you change files: open_issue with the issue's key, or \
create_issue once the requirements are clear. A session on a branch `steprail/<issue key>`, or in a \
Multica run, is already linked; open_issue without a key reads its issue.
2. Work in steps. End each step with finish_step: it runs the repository's checks, and when they \
pass it commits every change, pushes the branch and posts a step report on the issue.
3. Do not commit or push yourself. A commit made outside finish_step carries no trailers, and the \
next step report lists it as made outside the step tools.";

/// The step tools as an MCP server. A call runs on a blocking thread, one at a time, since each
/// moves the one checkout the tools serve.
#[derive(Clone)]
pub(crate) struct Server {
    tools: Arc<Mutex<StepTools>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct CreateIssue {
    /// The issue's title.
    title: String,
    /// The requirements refined in this session, in Markdown: what the work must do and how the
    /// team will know it is done.
    description: String,
    /// The Multica project the issue belongs to: its id, or a prefix of it, as
    /// `multica project list` shows. Ask the person when it is not clear which one.
    project: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct OpenIssue {
    /// The issue's key, such as `APP-12`. Leave it out to read the issue the session is linked to.
    key: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
struct FinishStep {
    /// The commit subject, one line, written as the repository's commit conventions require.
    title: String,
    /// What the step did and why, for the people following the issue: the commit body and the
    /// step report's text.
    summary: String,
}

#[tool_router]
impl Server {
    /// Creates a Multica issue from the requirements refined in this session and links the
    /// session to it, on a new branch `steprail/<issue key>` from the current commit; uncommitted
    /// changes come along. Use it for work that has no issue yet, and `open_issue` for an issue
    /// that exists. Local sessions only.
    #[tool]
    async fn create_issue(
        &self,
        Parameters(input): Parameters<CreateIssue>,
    ) -> Result<String, String> {
        self.call(move |tools| tools.create_issue(&input.title, &input.description, &input.project))
            .await
    }

    /// Reads a Multica issue, with its status, description and recent comments, and links the
    /// session to it on its branch `steprail/<issue key>`: the local branch if there is one, else
    /// the one someone pushed, else a new one from the current commit. Without a key it reads the
    /// issue the session is linked to. In a Multica run, that is the run's issue and no other.
    #[tool]
    async fn open_issue(&self, Parameters(input): Parameters<OpenIssue>) -> Result<String, String> {
        self.call(move |tools| tools.open_issue(input.key.as_deref()))
            .await
    }

    /// Ends a step. Runs the checks the repository declares in `steprail.toml` at the base commit;
    /// when every one passes, commits every change with the issue's trailers through the
    /// repository's hooks, pushes the branch and posts a step report on the issue. When the
    /// repository declares a pictures command, the report shows the pictures of the base commit and
    /// the step commit that differ; pictures that cannot be taken leave the step standing. When a check
    /// fails nothing is committed: fix what its output says and call it again. Call it at the end
    /// of each step instead of committing yourself.
    #[tool]
    async fn finish_step(
        &self,
        Parameters(input): Parameters<FinishStep>,
    ) -> Result<String, String> {
        self.call(move |tools| tools.finish_step(&input.title, &input.summary))
            .await
    }
}

impl Server {
    pub(crate) fn new(tools: StepTools) -> Self {
        Self {
            tools: Arc::new(Mutex::new(tools)),
        }
    }

    async fn call(
        &self,
        work: impl FnOnce(&StepTools) -> Result<String, StepError> + Send + 'static,
    ) -> Result<String, String> {
        let tools = Arc::clone(&self.tools);
        tokio::task::spawn_blocking(move || {
            let tools = tools.lock().unwrap_or_else(PoisonError::into_inner);
            work(&tools)
        })
        .await
        .map_err(|error| format!("the step tool stopped before it finished: {error}"))?
        .map_err(|error| error.to_string())
    }
}

#[tool_handler]
#[expect(
    clippy::unused_async_trait_impl,
    reason = "rmcp's tool_handler writes the trait's async methods"
)]
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("steprail", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }
}
