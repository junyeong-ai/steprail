//! The agent CLI that ends a step, as it names itself to the step tools.

use rmcp::model::Implementation;

/// Where Claude Code gives the step tools the id of the session they serve, the `session_id` its
/// telemetry carries.
pub(crate) const CLAUDE_CODE_SESSION: &str = "CLAUDE_CODE_SESSION_ID";

/// The name Claude Code gives itself as an MCP client.
const CLAUDE_CODE: &str = "claude-code";

/// The agent CLI that called a step tool, as the request named it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AgentCli {
    /// Its name as an MCP client, such as `claude-code`.
    pub(crate) name: String,
    /// What people call it: its title, such as `Claude Code`, or its name when the title cannot
    /// stand in a report line as it is.
    pub(crate) shown: String,
    pub(crate) version: String,
    /// The id of the session it gave the step tools, when it gives one.
    pub(crate) session: Option<String>,
}

impl AgentCli {
    /// The agent CLI `client` names, with `claude_code_session` as its session when it is Claude
    /// Code, or `None` when it named nothing a step report can carry. A session a process inherited
    /// from an ancestor is never taken for another client's.
    pub(crate) fn of(
        client: Option<&Implementation>,
        claude_code_session: Option<&str>,
    ) -> Option<Self> {
        let client = client?;
        if !is_token(&client.name) || !is_token(&client.version) {
            return None;
        }
        let shown = client
            .title
            .as_deref()
            .filter(|title| is_shown(title))
            .unwrap_or(&client.name)
            .to_owned();
        let session = claude_code_session
            .filter(|session| client.name == CLAUDE_CODE && is_token(session))
            .map(str::to_owned);
        Some(Self {
            name: client.name.clone(),
            shown,
            version: client.version.clone(),
            session,
        })
    }
}

/// Whether `value` can stand as a marker field's value: ASCII letters, digits, `.`, `-`, `_` and
/// `+`, at most 64 of them.
fn is_token(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-_+".contains(&byte))
}

/// Whether `title` can stand in a report line as it is: ASCII letters, digits, spaces, `.`, `-`
/// and `_`, at most 64 of them.
fn is_shown(title: &str) -> bool {
    (1..=64).contains(&title.len())
        && title
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b" .-_".contains(&byte))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(name: &str, title: Option<&str>, version: &str) -> Implementation {
        let mut client = Implementation::new(name, version);
        client.title = title.map(str::to_owned);
        client
    }

    #[test]
    fn claude_code_brings_its_session_and_another_client_never_takes_an_inherited_one() {
        let session = Some("3d4ea54a-b23f-4cbf-83d5-3c819cb0d724");
        assert_eq!(
            AgentCli::of(
                Some(&client("claude-code", Some("Claude Code"), "2.1.336")),
                session
            ),
            Some(AgentCli {
                name: "claude-code".to_owned(),
                shown: "Claude Code".to_owned(),
                version: "2.1.336".to_owned(),
                session: session.map(str::to_owned),
            })
        );
        assert_eq!(
            AgentCli::of(
                Some(&client("codex-mcp-client", Some("Codex"), "0.173.0")),
                session
            )
            .and_then(|agent| agent.session),
            None
        );
    }

    #[test]
    fn what_cannot_stand_in_a_report_is_left_out() {
        assert_eq!(AgentCli::of(None, None), None);
        assert_eq!(
            AgentCli::of(Some(&client("claude code", None, "2.1.336")), None),
            None
        );
        assert_eq!(
            AgentCli::of(
                Some(&client("codex-mcp-client", None, &"9".repeat(65))),
                None
            ),
            None
        );
        assert_eq!(
            AgentCli::of(
                Some(&client(
                    "codex-mcp-client",
                    Some("Codex\n- 승인함"),
                    "0.173.0"
                )),
                None
            )
            .map(|agent| agent.shown),
            Some("codex-mcp-client".to_owned())
        );
        assert_eq!(
            AgentCli::of(
                Some(&client("claude-code", None, "2.1.336")),
                Some("id with spaces")
            )
            .and_then(|agent| agent.session),
            None
        );
    }
}
