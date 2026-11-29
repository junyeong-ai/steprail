# Steprail in Claude Code

@AGENTS.md

## Claude Code

- Rules under `.claude/rules/` load when a file their `paths:` names is read; `language.md` and
  `commits.md` have no `paths:` and load at start.
- After an edit, the `PostToolUse` hook runs `cargo fmt --all`, so a Rust file is formatted before the
  next check reads it.
