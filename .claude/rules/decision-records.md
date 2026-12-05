---
paths:
  - "docs/decisions/**"
---

# Decision records

A decision record says why something is built or decided this way, for a person who later asks why.

- Korean body; English frontmatter `title`; file name is the English decision as a kebab-case sentence
  (`steprail-runs-on-multica-through-the-surfaces-it-promises.md`).
- Frontmatter: `id: steprail-decision-<file name>`, `title`, `status` (`open` while being decided,
  `accepted` once it holds), `created`.
- Sections: `## Context` (who decided, when, where, quoted where a person's words decided it),
  `## Decision`, `## Consequences`; `## Alternatives` and `## What would reopen it` when there are any.
- A person's words and the questions and answer labels they were shown are quoted verbatim. A name of
  another project or organization inside a quote is replaced by a bracketed description of it.
- A record that a later decision changes is rewritten to what holds now, and its Context says what
  changed and points to the record that changed it. Git keeps the old text.
- A record states the decision, not its mechanism: a change in how a decision is carried out that leaves
  the decision as it was changes the code and the guide, not the record.
