//! The commit message form `.claude/rules/commits.md` states: `<type>(<scope>): <Korean summary>`,
//! the scope optional, both sets closed.

use std::collections::BTreeSet;
use std::path::Path;

const TYPES: &[&str] = &["feat", "fix", "refactor", "docs", "test", "chore", "build"];

/// `harness`, plus each folder under `crates/` without its `steprail-` prefix.
pub fn scopes(root: &Path) -> BTreeSet<String> {
    let mut scopes = BTreeSet::from(["harness".to_owned()]);
    if let Ok(entries) = std::fs::read_dir(root.join("crates")) {
        for entry in entries.flatten() {
            if entry.path().is_dir() {
                let name = entry.file_name().to_string_lossy().into_owned();
                scopes.insert(name.strip_prefix("steprail-").unwrap_or(&name).to_owned());
            }
        }
    }
    scopes
}

pub fn check(message: &str, scopes: &BTreeSet<String>) -> Vec<String> {
    let subject = message
        .lines()
        .find(|line| !line.trim().is_empty() && !line.starts_with('#'))
        .unwrap_or_default();
    if ["Merge ", "Revert ", "fixup! ", "squash! "]
        .iter()
        .any(|prefix| subject.starts_with(prefix))
    {
        return Vec::new();
    }
    let Some((head, summary)) = subject.split_once(": ") else {
        return vec![format!(
            "commit-msg: `{subject}` is not `<type>(<scope>): <summary>`"
        )];
    };
    let mut findings = Vec::new();
    let (kind, scope) = match head.split_once('(') {
        Some((kind, rest)) => (kind, rest.strip_suffix(')')),
        None => (head, None),
    };
    if !TYPES.contains(&kind) {
        findings.push(format!(
            "commit-msg: type `{kind}` is not one of {}",
            TYPES.join(", ")
        ));
    }
    if head.contains('(') {
        match scope {
            Some(scope) if scopes.contains(scope) => {}
            Some(scope) => findings.push(format!(
                "commit-msg: scope `{scope}` is not one of {}",
                scopes.iter().cloned().collect::<Vec<_>>().join(", ")
            )),
            None => findings.push(format!("commit-msg: `{head}` does not close its scope")),
        }
    }
    if !summary
        .chars()
        .any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c))
    {
        findings.push("commit-msg: the summary has no Korean; write it in Korean".to_owned());
    }
    findings
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scopes() -> BTreeSet<String> {
        BTreeSet::from(["harness".to_owned(), "contract".to_owned()])
    }

    #[test]
    fn accepts_the_form() {
        let none: Vec<String> = Vec::new();
        for message in [
            "feat(contract): 검사의 제한 시간을 받는다\n\n본문",
            "docs: 용어 사전을 더한다",
            "Merge branch 'x'",
        ] {
            assert_eq!(check(message, &scopes()), none, "{message}");
        }
    }

    #[test]
    fn refuses_unknown_type_scope_and_english_summary() {
        assert_eq!(check("feature(contract): 무엇", &scopes()).len(), 1);
        assert_eq!(check("feat(web): 무엇", &scopes()).len(), 1);
        assert_eq!(check("feat(contract): add things", &scopes()).len(), 1);
        assert_eq!(check("add things", &scopes()).len(), 1);
    }
}
