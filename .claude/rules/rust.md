---
paths:
  - "crates/**/*.rs"
  - "xtask/**/*.rs"
  - "Cargo.toml"
  - "crates/*/Cargo.toml"
  - "xtask/Cargo.toml"
---

# Rust

`rustfmt` and `clippy` (`all` denied, `pedantic` warned, warnings denied in `check:fast`) hold what they
can; this rule is what they cannot.

## Errors

- A library crate returns its own `thiserror` enum whose variants name what the caller can act on.
  `anyhow` appears only in a binary's `main` and in `xtask`.
- No `unwrap` or `expect` outside tests, except on an invariant the code just established, with an
  `expect` message stating it.
- A fallback that changes the meaning of a result is a distinct variant or `Option`, never a default
  value that looks like success.
- An error names its cause in its message, since the step tools' results, the reports, the comments
  on an issue and the command line show the message alone. It does not also return the cause from
  `source()`, which a reporter walking the chain shows again: a named field holding the cause is
  `cause`, and a conversion `?` needs is an explicit `From`. `cargo xtask check` refuses `#[source]`,
  `#[from]` outside `#[error(transparent)]` and a field named `source`.

## Types

- A value with its own rules gets a newtype (`CommitSha`, `Timeout`); a raw `String` or `u64` that
  could be confused with another field does not cross a module boundary.
- A state with distinct cases is an enum, not booleans or an optional field that means "the other case".
- A serialized type lives in the crate that owns its format; a crate does not serialize another crate's
  internal types.

## Shape

- A crate has one responsibility, stated in its `Cargo.toml` `description` and its `lib.rs` doc comment.
- `pub` is the crate's contract. Prefer `pub(crate)`; every `pub` item has a doc comment
  (`missing_docs` warns).
- No `unsafe` (`unsafe_code = "forbid"`).

## Dependencies

- Add a dependency to `[workspace.dependencies]` at the version the registry reports that day, then
  `name.workspace = true` in the crate. `cargo deny check` holds licences and advisories.
- Prefer a crate already in `Cargo.lock` to a new one for the same job.

## Tests

- Test the behaviour a caller sees: a file's parse error, a check's refusal, a command's exit code.
- A guard's test exercises the rejected input and asserts the rejection.
- Integration tests go in `tests/`; unit tests sit in a `#[cfg(test)] mod tests` at the end of the file.
- A test that needs an agent CLI, a network or a Multica server does not run in `mise run check`; the
  milestone that needs it is verified against the real thing when it ends, and `docs/premises.md` keeps
  what was found.
