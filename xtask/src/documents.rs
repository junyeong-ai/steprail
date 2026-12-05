//! Holds the documents whose role is short to the length that role allows
//! (`.claude/rules/documents.md`): a word's meaning in `docs/glossary.md`, which every session loads, is
//! a definition, and how a concept behaves lives in the code and the guides.

use std::path::Path;

/// The most characters a meaning in `docs/glossary.md` holds: two sentences of definition.
const MEANING_MAX_CHARS: usize = 300;

pub fn check(root: &Path) -> Vec<String> {
    match std::fs::read_to_string(root.join("docs/glossary.md")) {
        Ok(glossary) => long_meanings(&glossary),
        Err(error) => vec![format!("documents: cannot read docs/glossary.md: {error}")],
    }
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
    fn a_meaning_is_measured_in_characters_not_bytes() {
        let korean = "가".repeat(MEANING_MAX_CHARS);
        let glossary = format!("| English | Meaning |\n|---|---|\n| word | {korean} |\n");
        assert_eq!(long_meanings(&glossary), Vec::<String>::new());
    }
}
