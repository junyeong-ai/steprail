//! Refuses the words `docs/glossary.md` lists under `Avoid` in Rust identifiers. Files are parsed with
//! `syn`, so comments, string literals and macro bodies are not read; the glossary's § What the check
//! reads states the limits.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use syn::visit::Visit;

const SCANNED: &[&str] = &["crates", "xtask"];

pub fn check(root: &Path) -> Vec<String> {
    let glossary = match std::fs::read_to_string(root.join("docs/glossary.md")) {
        Ok(text) => text,
        Err(error) => return vec![format!("glossary: cannot read docs/glossary.md: {error}")],
    };
    let avoided = avoided_words(&glossary);
    let mut findings = Vec::new();
    for dir in SCANNED {
        for file in rust_files(&root.join(dir)) {
            let shown = file
                .strip_prefix(root)
                .unwrap_or(&file)
                .display()
                .to_string();
            match std::fs::read_to_string(&file) {
                Ok(source) => findings.extend(find_avoided(&source, &avoided, &shown)),
                Err(error) => findings.push(format!("glossary: cannot read {shown}: {error}")),
            }
        }
    }
    findings
}

/// The words in the last cell of every table row whose header's last cell is `Avoid`.
fn avoided_words(glossary: &str) -> BTreeSet<String> {
    let mut words = BTreeSet::new();
    let mut in_avoid_table = false;
    for line in glossary.lines().map(str::trim) {
        if !line.starts_with('|') {
            in_avoid_table = false;
            continue;
        }
        let cells: Vec<&str> = line.trim_matches('|').split('|').map(str::trim).collect();
        let last = cells.last().copied().unwrap_or_default();
        if last == "Avoid" {
            in_avoid_table = true;
            continue;
        }
        if !in_avoid_table || last.starts_with("---") {
            continue;
        }
        words.extend(
            last.split(',')
                .map(|word| word.trim().trim_matches('`').to_lowercase())
                .filter(|word| !word.is_empty()),
        );
    }
    words
}

fn find_avoided(source: &str, avoided: &BTreeSet<String>, shown: &str) -> Vec<String> {
    let file = match syn::parse_file(source) {
        Ok(file) => file,
        Err(error) => return vec![format!("glossary: cannot parse {shown}: {error}")],
    };
    let mut visitor = Identifiers::default();
    visitor.visit_file(&file);
    let mut findings = Vec::new();
    for (line, ident) in visitor.found {
        for word in words(&ident) {
            if avoided.contains(&word) {
                findings.push(format!(
                    "glossary: {shown}:{line}: `{ident}` uses `{word}`, listed under Avoid in docs/glossary.md"
                ));
            }
        }
    }
    findings
}

#[derive(Default)]
struct Identifiers {
    found: Vec<(usize, String)>,
}

/// Reads the names the code declares. A path, an import, a method call or a field access only
/// refers to a name declared elsewhere: in this repository, where its declaration is read, or in
/// another crate, whose names are not this glossary's to choose. A name an import renames to is
/// declared here.
impl<'ast> Visit<'ast> for Identifiers {
    fn visit_ident(&mut self, ident: &'ast proc_macro2::Ident) {
        self.found
            .push((ident.span().start().line, ident.to_string()));
    }

    fn visit_path(&mut self, _: &'ast syn::Path) {}

    fn visit_use_tree(&mut self, tree: &'ast syn::UseTree) {
        match tree {
            syn::UseTree::Path(path) => self.visit_use_tree(&path.tree),
            syn::UseTree::Rename(rename) => self.visit_ident(&rename.rename),
            syn::UseTree::Group(group) => {
                for tree in &group.items {
                    self.visit_use_tree(tree);
                }
            }
            syn::UseTree::Name(_) | syn::UseTree::Glob(_) => {}
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast syn::ExprMethodCall) {
        self.visit_expr(&call.receiver);
        for argument in &call.args {
            self.visit_expr(argument);
        }
    }

    fn visit_member(&mut self, _: &'ast syn::Member) {}
}

/// Splits an identifier on `_` and on lower-to-upper case changes, lowercased.
fn words(ident: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in ident.trim_start_matches("r#").split('_') {
        let mut current = String::new();
        let mut previous_lower = false;
        for c in part.chars() {
            if c.is_ascii_uppercase() && previous_lower {
                out.push(std::mem::take(&mut current).to_lowercase());
            }
            previous_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
            current.push(c);
        }
        if !current.is_empty() {
            out.push(current.to_lowercase());
        }
    }
    out
}

fn rust_files(dir: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return files;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            files.extend(rust_files(&path));
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            files.push(path);
        }
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_only_the_avoid_column() {
        let glossary = "| A | Avoid |\n|---|---|\n| x | foo, `bar` |\n| y | |\n\n| A | B |\n|---|---|\n| z | qux |\n";
        assert_eq!(
            avoided_words(glossary).into_iter().collect::<Vec<_>>(),
            ["bar", "foo"]
        );
    }

    #[test]
    fn refuses_identifiers_but_not_strings_or_comments() {
        let avoided = BTreeSet::from(["foo".to_owned()]);
        let source = "struct BarFoo;\nfn f() {\n    let foo_count = \"foo\";\n    // foo\n    let foobar = 1;\n}\n";
        let lines: Vec<String> = find_avoided(source, &avoided, "f.rs")
            .iter()
            .map(|finding| finding.split(':').nth(2).unwrap_or_default().to_owned())
            .collect();
        assert_eq!(lines, ["1", "3"]);
    }

    #[test]
    fn reads_declared_names_not_names_declared_elsewhere() {
        let avoided = BTreeSet::from(["role".to_owned()]);
        let source = "use other::RoleServer;
use other::Thing as RoleThing;
fn f(context: other::RoleServer) {
    context.role_name();
    let _ = context.role;
    let role = 1;
}
";
        let lines: Vec<String> = find_avoided(source, &avoided, "f.rs")
            .iter()
            .map(|finding| finding.split(':').nth(2).unwrap_or_default().to_owned())
            .collect();
        assert_eq!(lines, ["2", "6"]);
    }
}
