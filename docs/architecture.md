# Architecture

What exists, how the parts depend on each other, and where a new part goes. This file states what exists;
what comes next is `docs/design/implementation-plan.md`.

## Parts

| Part | Where | What it is |
|---|---|---|
| Repository checks | `xtask` | Checks no linter covers: crate boundaries, glossary words, commit messages. Run as `cargo xtask`. |

## Layout

```
xtask/            repository checks (cargo xtask)
docs/             architecture and glossary
.claude/rules/    conventions, each loaded when a file it names is read
.githooks/        git hooks (mise run setup points git at them)
```

## Where a new part goes

| New part | Goes in | Its first commit also |
|---|---|---|
| A Rust crate | `crates/steprail-<part>/`, inheriting `[workspace.package]` and `[lints]` | lists it in `xtask/src/boundaries.rs` and § Dependency rules. The first crate also adds `"crates/*"` to the workspace `members`, `"crates/**/*.rs"` and `"crates/*/Cargo.toml"` to the `paths:` of `.claude/rules/rust.md`, and `"crates/**"` to those of `.claude/rules/naming.md`. |
| A workspace dependency | `[workspace.dependencies]` in the root `Cargo.toml`, used by `<name>.workspace = true` | |

## Dependency rules

`xtask/src/boundaries.rs` holds these; a crate not listed there fails `cargo xtask check`.

| Crate | May depend on (workspace crates) | Why |
|---|---|---|
| `xtask` | none | It checks the repository from outside the product. |
