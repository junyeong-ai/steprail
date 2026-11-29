//! The hidden identities: what a run's sandbox keeps the agent CLI's commands from reading, so a
//! mistake or a command an agent was talked into cannot act with the daemon owner's
//! infrastructure identities or answer for the owner in Multica. Forge and package registry
//! credentials, the run token and what the OS keychain holds are not among them.

/// Directories of identities that act on other systems, and the daemon owner's Multica sign-in.
pub(crate) const DIRECTORIES: &[&str] = &[
    "~/.ssh",
    "~/.aws",
    "~/.config/gcloud",
    "~/.azure",
    "~/.kube",
    "~/.multica",
];

/// Files of identities that act on other systems, and the agent CLIs' own sign-ins. Each agent CLI
/// reads its own in its own process, which the sandbox does not bound.
pub(crate) const FILES: &[&str] = &[
    "~/.docker/config.json",
    "~/.vault-token",
    "~/.terraform.d/credentials.tfrc.json",
    "~/.claude/.credentials.json",
    "~/.codex/auth.json",
];

/// Environment variables holding those identities or pointing at them, and the agent CLIs' keys.
pub(crate) const VARIABLES: &[&str] = &[
    "AWS_ACCESS_KEY_ID",
    "AWS_SECRET_ACCESS_KEY",
    "AWS_SESSION_TOKEN",
    "GOOGLE_APPLICATION_CREDENTIALS",
    "AZURE_CLIENT_SECRET",
    "VAULT_TOKEN",
    "KUBECONFIG",
    "ANTHROPIC_API_KEY",
    "CLAUDE_CODE_OAUTH_TOKEN",
    "OPENAI_API_KEY",
    "CODEX_API_KEY",
];
