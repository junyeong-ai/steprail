---
paths:
  - "crates/steprail-contract/**"
  - "contracts/**"
---

# Contracts

The formats Steprail versions because something built apart from it reads or writes them: the
repository contract `steprail.toml`, the commit trailers, the picture manifest `pictures.json`, the
items a roadmap command prints, the branch facts a branches command prints, and the reports
`steprail publish --format json` and `steprail work --format json` print. `steprail-contract`
owns them, and harness tools read the schemas under `contracts/`
(`docs/decisions/steprail-is-a-standalone-project-that-harness-tools-integrate-with-one-way.md`).

- **The Rust types are the source.** Change a type, run `mise run contracts`, and commit the files it
  rewrites under `contracts/` with it. `cargo xtask check` fails while one is stale or missing, or while
  `contracts/` holds a file no type renders.
- **v0 may change incompatibly.** From v1, a major version only gains optional fields and new variants an
  older reader can ignore; anything else is a new major version, rendered to a new file. The publish and
  work reports, the roadmap items and the branch facts are v1, and so is what tooling relies on beside
  them (exit statuses, `--branch`, the arguments, the roadmap and branches commands' input,
  `steprail schema`):
  `docs/guides/local-sessions.md` § 저장소의 도구가 기대는 약속 lists it. For a format a repository's
  command prints, an older reader is an older adapter: Steprail goes on accepting all it printed.
- **Release notes name every change to a v1 contract**: a field or value added, and a schema narrowed to
  what that version already prints.
- **A format Steprail reads from history stays readable in every version it had.** The repository contract
  is read at the base commit, trailers from commits already made, and a picture manifest from the base
  commit's evidence command; none of them can be rewritten, so a new major version is read beside the
  earlier ones, never in their place.
- **A v1 format's major version leaves in a later release than its successor arrives.** Tooling reads
  what the installed release prints, and a repository's command prints what the installed release reads,
  so the release that brings a new major version still offers or reads the old one, and the notes of a
  release say so when the next one drops it.
- **Add a field when the milestone that reads it lands**, not before. Lists are arrays of tables, so an
  entry can gain a field within a major version.
- Every field and variant has a doc comment; it becomes the schema description editors show.
- A value with its own format is a type that checks it as it is read (`Run`, `Timeout`, `WritablePath`),
  so the error carries its location. Rules across fields are checked after parsing and reported together.
- What Steprail reads refuses unknown keys. `version` is read before anything else, so a newer file is
  reported as newer rather than as unknown keys. The v1 formats carry their `version`: the publish and
  work reports for their readers, and the roadmap items and the branch facts for Steprail.
