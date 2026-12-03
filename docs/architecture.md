# Architecture

What exists, how the parts depend on each other, and where a new part goes. This file states what exists;
what comes next is `docs/design/implementation-plan.md`.

## Parts

| Part | Where | What it is |
|---|---|---|
| Contracts | `crates/steprail-contract` | The formats Steprail versions because tools built apart from it read or write them. The repository contract `steprail.toml`, read at the base commit: its setup commands, writable paths and checks. The trailers the step tools add to the commits they make. The picture manifest `pictures.json` a repository's pictures command writes. |
| Multica surfaces | `crates/steprail-multica` | What Steprail reads of Multica, and nothing else of it: whether a command was started for a run, from the integration-contract variables, and the `multica` CLI calls Steprail makes, signed in with a run's token or a person's own sign-in (an issue with its project, place in the plan of work and recent comments, its timeline, its runs, the unfinished issues of a project or of the workspace, creating one, moving it to a status, making it wait on another, the status catalog, the signed-in user, the workspace's members, agents, squads and projects, a project by its id or a prefix of one, an agent's runs and a run's issue, a project's repositories, checking one out, commenting and updating a comment, reading, creating and rewriting a doc), with the parts of their JSON it reads. |
| Step tools | `crates/steprail-cli` | The `steprail` command. `steprail mcp` is the MCP server an agent CLI starts at a checkout's root, in a local session or a run. `create_issue` and `open_issue` link the session to an issue: a local session by its branch `steprail/<issue key>`, a run by its context. Both commit on that issue's branch: `open_issue` follows it to the remote's when it was pushed from elsewhere, fast-forwarding the local branch, and refuses one that diverged. `list_work_in_flight` shows the other unfinished issues of the project with their plans and the paths their pushed branches changed, and the unfinished issues outside the project that the issue waits on or that wait on it, with their plans; with `scope: workspace`, the unfinished issues of the workspace or of the projects named, as `steprail work-in-flight` gathers them. `post_plan` posts the plan as the issue's next plan revision, a comment carrying the issues it relates to and what changed from the one before; records in Multica each relation the revision before did not name, a dependency as a blocker of the issue, and a conflict or a duplicate as a comment on the other issue; and moves the issue to backlog when the contract wants plans approved. `open_pull_request` hands the work over for review: with no uncommitted change, it runs every check, including those the contract runs only before a pull request, pushes, runs the contract's pull request command, which opens the branch's pull request or updates the open one and prints its URL last, and posts a review summary on the issue: the URL, the commits since the base commit with the plan revision each step commit's trailer names, the latest plan revision's approval, what the last step commit's report says of its pictures, and the checks, ending with a `pull-request` marker. `finish_step` refuses, when the contract wants plans approved, until a member who neither posted its latest plan revision nor is the identity the step tools write as moved the issue out of backlog after that revision, with neither changed since; it then runs the step checks of the contract at the base commit, commits with the trailers through the repository's hooks, pushes, and posts a step report on the issue, which names the paths other unfinished issues' branches changed too and ends with a `step-report` marker naming the commit, its base commit and how its pictures went. When the contract declares a pictures command, the report attaches the pictures of the base commit and the step commit that differ; the base commit's are taken in a temporary worktree and kept under the repository's common git directory. Every comment the step tools and the wrappers post opens with one plain line, which Multica's inbox and notifications show, and then, when someone must act, a quote saying what (`src/issue_comment.rs`); long lists fold. It calls `git` through its CLI, so the checkout's credential helpers and hooks apply. |
| Wrappers | `crates/steprail-cli` (`steprail-claude`, `steprail-codex`) | The command a custom runtime profile names, one per agent CLI. Outside a run, and for a call that runs no turn, it is the agent CLI unchanged. In a run it checks the project's one repository out through the daemon, moves the checkout to the issue's branch as `open_issue` does, reads the contract at the base commit, runs its setup commands outside the sandbox, and starts the agent CLI at the checkout's root in the agent CLI's sandbox, with the step tools as its MCP server. `steprail-claude` becomes Claude Code. `steprail-codex` starts `codex app-server` and relays the daemon's requests to it, opening at the checkout's root each thread the daemon opens in the workdir, and names the workdir Codex's project root so the daemon's instructions there load with the repository's. Both keep every agent CLI's project settings in the checkout from the agent. It passes on only the arguments it knows, and refuses on the issue a run it cannot prepare as the contract says or whose project pins its repository to a branch other than the remote's default. The hidden identities are listed in `src/hidden.rs`. |
| Work in flight of a workspace | `crates/steprail-cli` (`steprail work-in-flight`) | What a person runs, signed in as a member, to see the unfinished work of a workspace or of the projects named: the plans whose latest revision needs an approval it does not have, judged as `finish_step` judges it short of the one rule only the session that continues the work can apply, that its own identity did not make the move; the issues an agent or a squad has whose last run failed or was cancelled, with none going; the issues waiting on unfinished ones, an earlier stage told apart from a blocker set by hand; and the unfinished issues by project, each with the pull request its latest review summary names. It reads the timeline and runs of the 30 most recently active issues and counts the rest as unread, and counts the issues whose timeline or runs could not be read. It prints Korean Markdown, or writes it to a Multica doc that ends with a marker holding the digest of what it says: it rewrites only a doc that carries the marker, only when the digest changed, naming the revision it read, so Multica merges or refuses an edit made in between. A doc shows only projects named and visible to the whole workspace; an issue gathered from elsewhere, such as a blocker in another project, it names by key alone. |
| Smoke test | `crates/steprail-cli` (`steprail-smoke`) | The check a team runs against its Multica deployment before relying on it, signed in as a member, starting no agent CLI. It creates an issue for a check agent whose runtime profile names `steprail-smoke`, moves it out of backlog, and judges what the timeline recorded of that run. In the run, the same command is the probe: it posts and edits a plan revision with the run token, parks the issue in backlog and answers the daemon in the `claude` protocol. |
| Rendered contracts | `contracts/` | Schemas rendered from `steprail-contract`, one file per contract and major version (`<contract>.v<major>.<format>`). Never edited by hand. |
| Repository checks | `xtask` | Checks no linter covers (crate boundaries, glossary words, commit messages, contract freshness) and contract rendering. Run as `cargo xtask`. |

## Layout

```
crates/<name>/    Rust crates, one responsibility each, named steprail-<part>
contracts/        rendered contract schemas, committed
xtask/            repository checks (cargo xtask)
docs/             architecture, glossary, decision records, design records, premise checks and guides
.claude/rules/    conventions, each loaded when a file it names is read
.githooks/        git hooks (mise run setup points git at them)
```

## Where a new part goes

| New part | Goes in | Its first commit also |
|---|---|---|
| A Rust crate | `crates/steprail-<part>/`, inheriting `[workspace.package]` and `[lints]` | lists it in `xtask/src/boundaries.rs` and § Dependency rules |
| A rendered contract | `contracts/<contract>.v<major>.<format>` | an entry in `xtask/src/contracts.rs` |
| A workspace dependency | `[workspace.dependencies]` in the root `Cargo.toml`, used by `<name>.workspace = true` | |

## Dependency rules

`xtask/src/boundaries.rs` holds these; a crate not listed there fails `cargo xtask check`.

| Crate | May depend on (workspace crates) | Why |
|---|---|---|
| `steprail-cli` | `steprail-contract`, `steprail-multica` | Where the parts meet: it reads the contract, calls Multica and git, and serves the agent CLI. Nothing depends on it. |
| `steprail-contract` | none | Tools built apart from Steprail read its formats; it pulls in no code that runs a run. |
| `steprail-multica` | none | Multica changes quickly; what follows it stays in this crate. |
| `xtask` | `steprail-contract` | It renders the contracts from the crate that owns them. |
