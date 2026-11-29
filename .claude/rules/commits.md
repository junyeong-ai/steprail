# Commits

`<type>(<scope>): <Korean summary>`. `cargo xtask commit-msg` holds the form, run by `.githooks/commit-msg`.

| Type | The change |
|---|---|
| `feat` | a behaviour that was not there |
| `fix` | a behaviour that was wrong |
| `refactor` | the same behaviour, differently shaped |
| `docs` | what a document says |
| `test` | what a test covers |
| `chore` | dependencies, generated output, a move |
| `build` | how something is built or shipped |

The scope is optional and closed: `harness` for the root (rules, hooks, `xtask`, `mise.toml`), and each
folder under `crates/` without its `steprail-` prefix. A change across the product with no single part
takes no scope.

The body says why it was done this way, not what changed; the diff says what. Name a finding or a
cause by what it says. Cite code by its declaration, not a line number. One commit holds one decision
that can be reverted alone. End with the attribution trailer the session gives.
