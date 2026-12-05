//! Holds every relative link in the repository's tracked Markdown to a path that exists and, when it
//! names a heading, to a heading of that file, so a moved document or a renamed heading is caught
//! here rather than by the reader who follows the link.
//!
//! A heading's anchor is GitHub's: the heading's text without backticks, lower-cased, keeping letters,
//! digits, `_`, `-` and spaces, with spaces made `-`, and `-1`, `-2` after a repeated one. Links inside
//! code spans and fenced blocks are text, and a link with a scheme (`https://`, `mention://`) is not
//! the repository's to hold.

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::process::Command;

pub fn check(root: &Path) -> Vec<String> {
    let files = match tracked_markdown(root) {
        Ok(files) => files,
        Err(error) => return vec![format!("links: cannot list the tracked Markdown: {error}")],
    };
    let mut findings = Vec::new();
    for file in &files {
        match std::fs::read_to_string(root.join(file)) {
            Ok(text) => findings.extend(broken(root, file, &text)),
            Err(error) => findings.push(format!("links: cannot read {}: {error}", file.display())),
        }
    }
    findings
}

/// The Markdown files git tracks, relative to `root`.
fn tracked_markdown(root: &Path) -> Result<Vec<PathBuf>, String> {
    let output = Command::new("git")
        .args(["ls-files", "-z", "--", "*.md"])
        .current_dir(root)
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    Ok(output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(|name| PathBuf::from(String::from_utf8_lossy(name).into_owned()))
        .collect())
}

/// A finding for every relative link of `text`, the content of `file`, whose path does not exist
/// under `root` or whose heading the file it names does not have.
fn broken(root: &Path, file: &Path, text: &str) -> Vec<String> {
    let mut findings = Vec::new();
    for (line, target) in links(text) {
        let (path, heading) = target
            .split_once('#')
            .map_or((target.as_str(), None), |(path, heading)| {
                (path, Some(heading))
            });
        let at = format!("links: {}:{line}: `{target}`", file.display());
        let linked = if path.is_empty() {
            file.to_path_buf()
        } else {
            let linked = normalized(&file.parent().unwrap_or(Path::new("")).join(path));
            if !root.join(&linked).exists() {
                findings.push(format!(
                    "{at} names {}, which does not exist; point it at the file's current path",
                    linked.display()
                ));
                continue;
            }
            linked
        };
        let Some(heading) = heading else {
            continue;
        };
        let headings = if path.is_empty() {
            anchors(text)
        } else if linked
            .extension()
            .is_some_and(|extension| extension == "md")
        {
            match std::fs::read_to_string(root.join(&linked)) {
                Ok(linked) => anchors(&linked),
                Err(error) => {
                    findings.push(format!("{at}: cannot read {}: {error}", linked.display()));
                    continue;
                }
            }
        } else {
            continue;
        };
        if !headings.iter().any(|anchor| anchor == heading) {
            findings.push(format!(
                "{at} names no heading of {}; point it at one of its headings",
                linked.display()
            ));
        }
    }
    findings
}

/// `path` with its `.` and `..` components resolved, as a reader names the file.
fn normalized(path: &Path) -> PathBuf {
    let mut resolved = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir if resolved.file_name().is_some() => {
                resolved.pop();
            }
            other => resolved.push(other),
        }
    }
    resolved
}

/// The relative link targets of `text` with their 1-based lines, outside fenced blocks and code
/// spans.
fn links(text: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    for (index, line) in prose_lines(text) {
        let prose = without_code_spans(line);
        let mut rest = prose.as_str();
        while let Some(start) = rest.find("](") {
            rest = &rest[start + 2..];
            let Some(end) = rest.find(')') else {
                break;
            };
            let target = rest[..end].split_whitespace().next().unwrap_or("");
            if !target.is_empty() && !target.contains(':') {
                found.push((index + 1, target.to_owned()));
            }
            rest = &rest[end..];
        }
    }
    found
}

/// The anchors GitHub gives the headings of `text`.
fn anchors(text: &str) -> Vec<String> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut anchors = Vec::new();
    for (_, line) in prose_lines(text) {
        let level = line.chars().take_while(|char| *char == '#').count();
        let Some(heading) = line
            .get(level..)
            .filter(|_| (1..=6).contains(&level))
            .and_then(|rest| rest.strip_prefix(' '))
        else {
            continue;
        };
        let slug: String = heading
            .trim()
            .trim_end_matches('#')
            .trim_end()
            .to_lowercase()
            .chars()
            .filter(|char| char.is_alphanumeric() || matches!(char, '_' | '-' | ' '))
            .map(|char| if char == ' ' { '-' } else { char })
            .collect();
        let repeated = seen.entry(slug.clone()).or_insert(0);
        anchors.push(if *repeated == 0 {
            slug
        } else {
            format!("{slug}-{repeated}")
        });
        *repeated += 1;
    }
    anchors
}

/// The lines of `text` outside fenced code blocks, with their 0-based indices.
fn prose_lines(text: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut fence: Option<&str> = None;
    text.lines().enumerate().filter(move |(_, line)| {
        let trimmed = line.trim_start();
        let marker = ["```", "~~~"]
            .into_iter()
            .find(|marker| trimmed.starts_with(marker));
        match (fence, marker) {
            (None, Some(marker)) => {
                fence = Some(marker);
                false
            }
            (Some(open), Some(marker)) if open == marker => {
                fence = None;
                false
            }
            (Some(_), _) => false,
            (None, None) => true,
        }
    })
}

/// `line` with its code spans removed: a run of backticks up to the next run of the same length.
fn without_code_spans(line: &str) -> String {
    let mut prose = String::new();
    let mut rest = line;
    while let Some(start) = rest.find('`') {
        prose.push_str(&rest[..start]);
        let run = rest[start..]
            .chars()
            .take_while(|char| *char == '`')
            .count();
        let after = &rest[start + run..];
        let fence = "`".repeat(run);
        let close = after.match_indices(&fence).find(|(at, _)| {
            !after[at + run..].starts_with('`') && (*at == 0 || !after[..*at].ends_with('`'))
        });
        let Some((at, _)) = close else {
            prose.push_str(&rest[start..]);
            return prose;
        };
        rest = &after[at + run..];
    }
    prose.push_str(rest);
    prose
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn anchors_are_github_s_with_korean_kept_and_repeats_numbered() {
        let text = "# Steprail 설계의 전제\n## Modules of `steprail-cli`\n```\n# not a heading\n```\n## 댓글\n### 댓글\n#nospace\n";
        assert_eq!(
            anchors(text),
            [
                "steprail-설계의-전제",
                "modules-of-steprail-cli",
                "댓글",
                "댓글-1"
            ]
        );
    }

    #[test]
    fn links_in_code_and_with_a_scheme_are_text() {
        let text = "See [a](a.md#x) and `[b](b.md)` and ``[c](c.md) ` `` and [d](https://example.com).\n```\n[e](e.md)\n```\n[f](f.md \"title\")\n";
        assert_eq!(
            links(text),
            [(1, "a.md#x".to_owned()), (5, "f.md".to_owned())]
        );
    }

    #[test]
    fn a_link_to_a_missing_file_or_heading_is_refused_and_a_live_one_passes() {
        let root = std::env::temp_dir().join(format!("xtask-links-{}", std::process::id()));
        std::fs::create_dir_all(root.join("docs/guides")).expect("the scratch root is writable");
        std::fs::write(root.join("docs/premises.md"), "# 전제\n## 댓글\n")
            .expect("the scratch root is writable");
        let guide = Path::new("docs/guides/x.md");
        let text = "[a](../premises.md#댓글) [b](../premises.md#5-샌드박스) [c](../gone.md) [d](#here) [e](#there)\n# Here\n";
        let found = broken(&root, guide, text);
        std::fs::remove_dir_all(&root).expect("the scratch root is removable");
        assert_eq!(
            found,
            [
                "links: docs/guides/x.md:1: `../premises.md#5-샌드박스` names no heading of docs/premises.md; point it at one of its headings",
                "links: docs/guides/x.md:1: `../gone.md` names docs/gone.md, which does not exist; point it at the file's current path",
                "links: docs/guides/x.md:1: `#there` names no heading of docs/guides/x.md; point it at one of its headings",
            ]
        );
    }
}
