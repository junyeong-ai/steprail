# Steprail

Steprail makes the changes coding agents leave in a repository trustworthy. People work in Claude Code
or Codex sessions at the root of their own checkout, where the repository's harness applies, and the team follows the
work on a Multica issue. Steprail adds two parts: step tools, an MCP server the agent calls to link its
session to an issue and to check, commit, push and report each step there in a comment, with commands a
person or the repository's tooling runs in a checkout, such as publishing its unpushed work to the issue; and a wrapper that
runs work handed to Multica without a person, starting the agent CLI in a sandbox at the checkout's root.
Work now centers on showing and coordinating the work in flight: linking issues and branches, publishing
unpushed work, the work in flight and its overlaps, scopes and their notices, questions and new comments, and
keeping the board to what the repository's git says: its roadmap's items and where each branch's work stands.
The step tools that commit and the wrapper keep working but gain nothing new until their reopen conditions
hold. The product's scope is
`docs/decisions/people-work-in-local-sessions-and-the-multica-issue-is-what-the-team-shares.md`,
`docs/decisions/steprail-runs-on-multica-through-the-surfaces-it-promises.md` and
`docs/decisions/steprail-centers-on-showing-and-coordinating-the-work-in-flight-and-freezes-the-step-tools-that-commit-and-the-wrappers.md`.

This repository is built mostly by agents. Its structure is chosen so an agent can find the one place a
fact lives, and so a mistake is caught by a check rather than by a reader.

## Map

`docs/architecture.md`: the parts that exist, the layout, where a new part goes, and which crate may depend
on which.

| The question | Where the answer lives |
|---|---|
| Which word names a concept | `docs/glossary.md` (below) |
| How a name, a file or a commit is formed | `.claude/rules/naming.md`, `.claude/rules/commits.md` |
| Which language a sentence is written in | `.claude/rules/language.md` |
| How Rust here is written | `.claude/rules/rust.md` |
| What a contract (`steprail.toml`) may and may not change | `.claude/rules/contracts.md` |
| How the rules, hooks and checks are kept | `.claude/rules/harness.md` |
| Why something is built or decided this way | `docs/decisions/`, in Korean; how a record is written is `.claude/rules/decision-records.md` |
| What was verified about Multica and the agent CLIs, and how | `docs/premises.md`, in Korean |
| How a person installs and uses Steprail | `docs/guides/`, in Korean |
| What a design weighed before it was decided | `docs/design/`, in Korean |
| What comes next | `docs/design/implementation-plan.md` |
| Exactly how a part behaves | its module's doc comments and tests |
| Which kind of fact lives where | `.claude/rules/documents.md` |

Find the one place a fact lives before writing it again; point to it instead.

## Vocabulary

@docs/glossary.md

## How to work

- **Find the sibling first.** Mirror the closest pattern here; say so when there is none.
- **Couple to nothing but what Steprail runs on.** Multica and the agent CLIs (Claude Code, Codex) are
  named. Any other repository is read for ideas only: nothing here names it, its paths or its identifiers.
  No organization's domain, address or network detail appears in code, documents or commits; an example
  uses `example.com`.
- **Small reversible steps.** Change one thing, run `mise run check:fast`, commit. Committing on a branch
  is pre-authorized. Never commit on `main`.
- **Implement as though it had always been this way.** Delete what a change replaces, update every
  consumer in the same change, and leave no compatibility shim or comment about what the code used to do.
- **Each fact lives where it changes at its own pace.** What is planned lives in
  `docs/design/implementation-plan.md` until it lands, and then leaves it. A design record is frozen once its
  milestone lands; how the code behaves now is the code's to say (`.claude/rules/documents.md`).
- **A recurring, checkable mistake earns a check.** Add it to `xtask` or a lint rather than a sentence,
  when the check costs less than the mistakes it stops.
- **Change approach after two failures from the same cause.** Report instead of trying a third time.
- **Never bypass a check.** No `--no-verify`, no deleting or weakening a test to get past it.

## Verification

```bash
mise run setup        # once per clone: point git at .githooks
mise run check:fast   # what a commit runs: rustfmt, clippy -D warnings, typos, cargo xtask check, workflow lints
mise run check        # check:fast, every test (nextest) and cargo deny: before a push
mise run contracts    # rewrite contracts/ after changing a type a contract is rendered from
```

The commit hook refuses a commit on `main`, scans staged changes with `gitleaks`, and runs `check:fast`;
the message hook holds the message to `.claude/rules/commits.md`. CI runs `mise run check` on Linux and
macOS for every push to `main` and every pull request.

A release is a version tag. Raise `version` in `[workspace.package]`, push that commit to `main`, and once
its check passes, push an annotated tag `v<version>` whose subject is the release's title and whose body
is its notes, in Korean. `release.yml` refuses a tag that names another version or a commit whose check
has not passed, and publishes the binaries for macOS and Linux with their checksums and provenance.
