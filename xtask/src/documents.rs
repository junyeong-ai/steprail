//! Holds the documents whose role is short to that role (`.claude/rules/documents.md`): a word's
//! meaning in `docs/glossary.md`, which every session loads, is a definition, and `docs/architecture.md`
//! is a map whose cells point to the code that says how each part behaves, naming every module of
//! `steprail-cli`.

use std::path::Path;

/// The most characters a meaning in `docs/glossary.md` holds: two sentences of definition.
const MEANING_MAX_CHARS: usize = 300;

/// The most characters a table cell of `docs/architecture.md` holds: a line of what a part is.
const CELL_MAX_CHARS: usize = 300;

/// The crate whose modules `docs/architecture.md` maps one by one.
const MAPPED: &str = "crates/steprail-cli/src";

pub fn check(root: &Path) -> Vec<String> {
    let mut findings = match std::fs::read_to_string(root.join("docs/glossary.md")) {
        Ok(glossary) => long_meanings(&glossary),
        Err(error) => vec![format!("documents: cannot read docs/glossary.md: {error}")],
    };
    match std::fs::read_to_string(root.join("docs/architecture.md")) {
        Ok(architecture) => {
            findings.extend(long_cells(&architecture));
            findings.extend(unmapped(&architecture, &modules(&root.join(MAPPED))));
        }
        Err(error) => findings.push(format!(
            "documents: cannot read docs/architecture.md: {error}"
        )),
    }
    findings
}

/// A finding for every table cell of `architecture` longer than a line of what a part is.
fn long_cells(architecture: &str) -> Vec<String> {
    let mut findings = Vec::new();
    for (index, line) in architecture.lines().enumerate() {
        let line = line.trim();
        if !line.starts_with('|') || line.starts_with("|---") {
            continue;
        }
        for cell in line.trim_matches('|').split('|').map(str::trim) {
            let chars = cell.chars().count();
            if chars > CELL_MAX_CHARS {
                findings.push(format!(
                    "documents: docs/architecture.md:{}: a cell of {chars} characters is past the {CELL_MAX_CHARS} a line of the map holds; say how the part behaves in its module's doc comments",
                    index + 1
                ));
            }
        }
    }
    findings
}

/// The module files directly in `dir`, but `lib.rs`, and its directories, as the map names them:
/// `step_tools.rs`, `wrapper/`.
fn modules(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if path.is_dir() && name != "bin" {
                Some(format!("{name}/"))
            } else if path.extension().is_some_and(|extension| extension == "rs")
                && name != "lib.rs"
            {
                Some(name)
            } else {
                None
            }
        })
        .collect();
    names.sort();
    names
}

/// A finding for every module `architecture` does not name in backticks.
fn unmapped(architecture: &str, modules: &[String]) -> Vec<String> {
    modules
        .iter()
        .filter(|module| !architecture.contains(&format!("`{module}`")))
        .map(|module| {
            format!(
                "documents: docs/architecture.md: {MAPPED}/{module} is not on the map of `steprail-cli`'s modules; add it to the row of its concern"
            )
        })
        .collect()
}

/// A finding for every row whose `Meaning` cell is longer than a definition, naming the row by its
/// first English word as the `English` column holds it, or by its line when the table has none.
fn long_meanings(glossary: &str) -> Vec<String> {
    let mut findings = Vec::new();
    let mut columns: Option<(usize, Option<usize>)> = None;
    for (index, line) in glossary.lines().enumerate() {
        let line = line.trim();
        if !line.starts_with('|') {
            columns = None;
            continue;
        }
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        let Some((meaning, english)) = columns else {
            columns = cells
                .iter()
                .position(|cell| *cell == "Meaning")
                .map(|meaning| (meaning, cells.iter().position(|cell| *cell == "English")));
            continue;
        };
        if cells.first().is_some_and(|cell| cell.starts_with("---")) {
            continue;
        }
        let Some(cell) = cells.get(meaning) else {
            continue;
        };
        let chars = cell.chars().count();
        if chars > MEANING_MAX_CHARS {
            let named = english
                .and_then(|english| cells.get(english))
                .map_or_else(|| format!("line {}", index + 1), |word| format!("`{word}`"));
            findings.push(format!(
                "documents: docs/glossary.md:{}: the meaning of {named} is {chars} characters, past the {MEANING_MAX_CHARS} a definition holds; move how it behaves to the code or the guide",
                index + 1
            ));
        }
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_meaning_longer_than_a_definition_is_refused_by_its_word() {
        let long = "x".repeat(MEANING_MAX_CHARS + 1);
        let glossary = format!(
            "| 한국어 | English | Meaning |\n|---|---|---|\n| 가 | short | Fine. |\n| 나 | long | {long} |\n\n| Other | Meaning |\n|---|---|\n| {long} | ok |\n"
        );
        assert_eq!(
            long_meanings(&glossary),
            [format!(
                "documents: docs/glossary.md:4: the meaning of `long` is {} characters, past the {MEANING_MAX_CHARS} a definition holds; move how it behaves to the code or the guide",
                MEANING_MAX_CHARS + 1
            )]
        );
    }

    #[test]
    fn a_map_cell_past_a_line_and_a_module_off_the_map_are_refused() {
        let architecture = format!(
            "| Module | What it holds |\n|---|---|\n| `git.rs` | Every git call |\n| `x` | {} |\n",
            "y".repeat(CELL_MAX_CHARS + 1)
        );
        assert_eq!(long_cells(&architecture).len(), 1);
        assert_eq!(
            unmapped(
                &architecture,
                &["git.rs".to_owned(), "scope_notice.rs".to_owned()]
            ),
            [format!(
                "documents: docs/architecture.md: {MAPPED}/scope_notice.rs is not on the map of `steprail-cli`'s modules; add it to the row of its concern"
            )]
        );
    }

    #[test]
    fn a_meaning_is_measured_in_characters_not_bytes() {
        let korean = "가".repeat(MEANING_MAX_CHARS);
        let glossary = format!("| English | Meaning |\n|---|---|\n| word | {korean} |\n");
        assert_eq!(long_meanings(&glossary), Vec::<String>::new());
    }
}
