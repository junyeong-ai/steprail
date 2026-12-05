---
paths:
  - "docs/**"
  - "README.md"
  - "AGENTS.md"
---

# Documents

Each kind of fact has one home, chosen by how often it changes
(`docs/decisions/documents-keep-each-kind-of-fact-in-one-home-chosen-by-how-often-it-changes.md`). Write a
fact in its home and point to it from anywhere else.

| The fact | Changes when | Its home |
|---|---|---|
| Why the scope and a boundary are as they are | the decision changes | `docs/decisions/`, at the level of the decision, not its mechanism |
| What a design weighed | never, once its milestone lands | `docs/design/` |
| A word | a concept is added | `docs/glossary.md` |
| A convention | an agreement changes | `AGENTS.md`, `.claude/rules/` |
| The parts, where they live, what may depend on what | a part is added or changes its job | `docs/architecture.md`: each part, one line of what it does, its modules |
| A public format | its version | `contracts/`, rendered from types |
| What a person does with Steprail | a release changes it | `docs/guides/`, one guide per task |
| Exactly how a part behaves | every change | the code: doc comments, tests, the MCP tools' descriptions |
| What Multica or an agent CLI does | their version | `docs/premises.md`, by topic: a fact current code or a decision relies on, as a row naming its version and method, and what is still unchecked. A row checked again is rewritten; how a measurement was run, a superseded result and a log of a Steprail flow stay in git history |
| What comes next | it lands | `docs/design/implementation-plan.md` |

- A design record is frozen once its milestone lands. Its status line says where the current behaviour
  lives, and what it left to check moves to the unverified list of its topic in `docs/premises.md`.
- A document says what the code cannot: why, the constraints, what upstream does, the words, the map and
  what a person does. It does not restate how a part behaves.
- A meaning in `docs/glossary.md` is a definition of at most 300 characters, and a table cell of
  `docs/architecture.md` a line of at most 300. The map names every module of `steprail-cli`.
  `cargo xtask check` refuses a longer one and an unmapped module.
- A relative link names a file that exists and, after `#`, one of its headings, so renaming a heading
  means updating what links to it. `cargo xtask check` refuses a broken one.
