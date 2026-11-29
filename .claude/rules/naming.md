---
paths:
  - "crates/**"
  - "xtask/**"
  - "docs/glossary.md"
  - "Cargo.toml"
---

# Naming

`docs/glossary.md` owns the words; this rule owns their form. Name a new concept in the glossary in the
same commit that first uses it. A word in a glossary `Avoid` cell fails `cargo xtask check`.

| Position | Form | Example |
|---|---|---|
| Crate | `steprail-<part>`, kebab-case | `steprail-contract` |
| Binary | `steprail`; another command a runtime profile names is `steprail-<what it runs>`, one token, since a runtime profile's command is one: a wrapper names its agent CLI | `steprail-claude`, `steprail-smoke` |
| Rust module and file | snake_case, named for its concept | `commit_msg.rs` |
| Rust type, trait, enum variant | UpperCamelCase | `AgentCli::ClaudeCode` |
| Rust function, field, variable | snake_case | `base_commit` |
| Constant | SCREAMING_SNAKE | `TYPES` |
| Wire value (JSON field, TOML key, enum tag) | snake_case, via `#[serde(rename_all = "snake_case")]` | `merge_commit` |
| Environment variable | `STEPRAIL_<CONCERN>` | |
| Git trailer | `Steprail-<Concept>`, words capitalized and joined by `-` | `Steprail-Plan-Revision` |
| Directory and non-Rust file | kebab-case, English, ASCII | `implementation-plan.md` |

A name says what the thing is in the domain, not how it is built. Do not abbreviate (`message`, not `msg`)
except where the glossary or an outside contract does (`sha`, `url`, `cli`). A file or folder never
carries a date or a counter; order lives in git.

Multica's own values keep Multica's spelling where they cross into Steprail (`MULTICA_TASK_ID`,
`actor_type`); the Rust name for what they hold follows the glossary (`run_id`).
