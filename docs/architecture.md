# Architecture

What exists, how the parts depend on each other, and where a new part goes: a map, whose rows point to
the code that says how each part behaves. What comes next is `docs/design/implementation-plan.md`.

## Parts

| Part | Where | What it is |
|---|---|---|
| Contracts | `crates/steprail-contract` | The formats tools built apart from Steprail read or write, each with a JSON Schema: the repository contract `steprail.toml`, the commit trailers, the picture manifest, the roadmap items, the branch facts, the publish report and the work report. |
| Multica surfaces | `crates/steprail-multica` | What Steprail reads and writes of Multica, through the `multica` CLI and nothing else (`cli.rs`), with the ids it hands out (`ids.rs`), how it tells repositories apart (`repository.rs`) and the context a daemon gives a run (`run.rs`). |
| Processes | `crates/steprail-process` | Running a command within a time limit, in a process group of its own and with its output passed through files, and killing those groups when the process is told to end, at once or after its caller undoes what it started. Every `git`, `multica` and contract command runs this way. |
| Step tools | `crates/steprail-cli` (`steprail mcp`) | The MCP server an agent CLI starts at a checkout's root, in a local session or a run. It links the session to an issue, posts plan revisions, and at each step boundary checks, commits, pushes and reports; `--without-steps` offers only the tools that commit nothing. |
| Wrappers | `crates/steprail-cli` (`steprail-claude`, `steprail-codex`) | The commands custom runtime profiles name. In a run they check the repository out, run its setup commands, prepare the sandbox and become the agent CLI with the step tools; outside a run they are the agent CLI unchanged. |
| Publishing | `crates/steprail-cli` (`steprail publish`) | Writes a checkout's unpushed work on its issue as a snapshot, for one worktree or every worktree of a clone, and keeps scope notices on the other issues that share its scopes. |
| New comments | `crates/steprail-cli` (`steprail new-comments`, `steprail ask`) | Prints what a checkout has not read of its issue's conversation, from the read position the step tools keep, and asks another issue a question. |
| Roadmap | `crates/steprail-cli` (`steprail roadmap`) | Keeps an issue on the board for each item the repository's roadmap command prints, which the work becomes or goes under, until the roadmap says the item was done or dropped. |
| Work in flight of a workspace | `crates/steprail-cli` (`steprail work-in-flight`) | The unfinished work of a workspace for the people who follow it, what waits on someone first, as Markdown or a Multica doc. |
| Smoke test | `crates/steprail-cli` (`steprail-smoke`) | The check a team runs against its Multica deployment, as a member, of the server behaviours approvals and the step tools rely on. |
| Rendered contracts | `contracts/` | Schemas rendered from `steprail-contract`, one file per contract and major version (`<contract>.v<major>.<format>`). Never edited by hand. |
| Repository checks | `xtask` | Checks no linter covers (crate boundaries, glossary words, error causes, the length of short documents, relative links, commit messages, contract freshness) and contract rendering. Run as `cargo xtask`. |

### Modules of `steprail-cli`

Where each concern of the `steprail` binaries lives. A module's doc comments and tests say exactly how it
behaves.

| Module | What it holds |
|---|---|
| `step_tools.rs`, `mcp.rs` | The step tools' calls, and the MCP server that offers them with the instructions an agent reads first |
| `approval.rs`, `plan_revision.rs` | Plan revisions with the relations they name, and whether the latest is approved |
| `writer.rs`, `stacking.rs` | Who may write an issue's branch now, and stacking a checkout's unpushed commits on what another writer pushed first |
| `checks.rs`, `host_command.rs`, `timeout.rs`, `output.rs` | Running the contract's checks and the host commands the agent asks for within their limits, and the tail of an output an agent reads |
| `step_report.rs`, `pull_request.rs`, `pictures.rs` | The step report, the pull request with its review summary, and the pictures they compare |
| `issue_branch.rs`, `base_branch.rs`, `base_commit.rs` | The branch an issue records, the branch it starts on and the commit it started from |
| `issue_status.rs`, `issue_comment.rs`, `marker.rs` | The status a local session's issue moves to, the layout of every comment Steprail posts, and the markers it reads back |
| `requirement_sources.rs`, `setup.rs` | The requirement sources with their digest, and the setup commands that prepare a checkout |
| `publish.rs`, `snapshot.rs`, `planned_scopes.rs`, `scope_notice.rs` | `steprail publish`, the snapshot it writes, the planned scopes it declares and the scope notices it keeps |
| `work.rs` | `steprail work`: the verbs that move the issue a branch records through the stages of its work |
| `branches.rs` | `steprail branches`: brings each branch's issue to where the repository's branches command says its work stands, by the work verbs' rules, from any checkout |
| `roadmap.rs` | `steprail roadmap`: the issue kept for each item of the repository's roadmap, and how items' issues are found by key and ref |
| `new_comments.rs`, `question.rs` | The read position, the new comments and the questions between issues |
| `work_in_flight.rs`, `work_in_flight/` | The work in flight beside an issue and across a workspace, and its Multica doc |
| `wrapper.rs`, `wrapper/`, `hidden.rs` | The wrappers and the hidden identities their sandbox keeps from the agent CLI |
| `git.rs`, `agent_cli.rs`, `in_zone.rs`, `sha256.rs` | Every git call, the agent CLI that ends a step, times in the reader's zone, and digests |
| `smoke.rs` | The smoke test |

## Layout

```
crates/<name>/    Rust crates, one responsibility each, named steprail-<part>
contracts/        rendered contract schemas, committed
xtask/            repository checks (cargo xtask)
docs/             architecture, glossary, decision records, design records, premise checks and guides
.claude/rules/    conventions, each loaded when a file it names is read
.githooks/        git hooks (mise run setup points git at them)
.github/workflows/ CI: the checks of every push and pull request, and the release a version tag builds
```

## Where a new part goes

| New part | Goes in | Its first commit also |
|---|---|---|
| A Rust crate | `crates/steprail-<part>/`, inheriting `[workspace.package]` and `[lints]` | lists it in `xtask/src/boundaries.rs` and § Dependency rules |
| A rendered contract | `contracts/<contract>.v<major>.<format>` | an entry in `crates/steprail-contract/src/schemas.rs` |
| A workspace dependency | `[workspace.dependencies]` in the root `Cargo.toml`, used by `<name>.workspace = true` | |

## Dependency rules

`xtask/src/boundaries.rs` holds these; a crate not listed there fails `cargo xtask check`.

| Crate | May depend on (workspace crates) | Why |
|---|---|---|
| `steprail-cli` | `steprail-contract`, `steprail-multica`, `steprail-process` | Where the parts meet: it reads the contract, calls Multica and git, and serves the agent CLI. Nothing depends on it. |
| `steprail-contract` | none | Tools built apart from Steprail read its formats; it pulls in no code that runs a run. |
| `steprail-multica` | `steprail-process` | Multica changes quickly; what follows it stays in this crate. It runs the CLI within a time limit as every other command runs. |
| `steprail-process` | none | Running a process knows nothing of Steprail's parts. |
| `xtask` | `steprail-contract` | It renders the contracts from the crate that owns them. |
