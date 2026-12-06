//! Refuses an error type that returns its cause from `source()`. An error here names its cause in
//! its message, which is all the step tools' results, the reports, the comments on an issue and the
//! command line show, so a cause it also returned would be shown twice by a reporter that walks the
//! chain. thiserror returns the field marked `#[source]` or `#[from]`, or else the field named
//! `source`; a variant marked `#[error(transparent)]` returns what its one field returns.

use std::path::Path;

use syn::ext::IdentExt;
use syn::visit::Visit;

use crate::{SCANNED, rust_files};

pub fn check(root: &Path) -> Vec<String> {
    let mut findings = Vec::new();
    for dir in SCANNED {
        for file in rust_files(&root.join(dir)) {
            let shown = file
                .strip_prefix(root)
                .unwrap_or(&file)
                .display()
                .to_string();
            match std::fs::read_to_string(&file) {
                Ok(code) => findings.extend(find_returned(&code, &shown)),
                Err(error) => findings.push(format!("errors: cannot read {shown}: {error}")),
            }
        }
    }
    findings
}

fn find_returned(code: &str, shown: &str) -> Vec<String> {
    let file = match syn::parse_file(code) {
        Ok(file) => file,
        Err(error) => return vec![format!("errors: cannot parse {shown}: {error}")],
    };
    let mut visitor = ErrorTypes::default();
    visitor.visit_file(&file);
    visitor
        .returned
        .into_iter()
        .map(|returned| {
            format!(
                "errors: {shown}:{}: `{}` returns its field `{}` from `source()`; name the cause in the message alone (.claude/rules/rust.md § Errors)",
                returned.line, returned.error, returned.field
            )
        })
        .collect()
}

/// A field an error type returns from `source()`.
#[derive(Debug, PartialEq, Eq)]
struct Returned {
    line: usize,
    error: String,
    field: String,
}

#[derive(Default)]
struct ErrorTypes {
    returned: Vec<Returned>,
}

impl<'ast> Visit<'ast> for ErrorTypes {
    fn visit_item_struct(&mut self, item: &'ast syn::ItemStruct) {
        if derives_error(&item.attrs) {
            self.read(&item.ident.to_string(), &item.attrs, &item.fields);
        }
        syn::visit::visit_item_struct(self, item);
    }

    fn visit_item_enum(&mut self, item: &'ast syn::ItemEnum) {
        if derives_error(&item.attrs) {
            for variant in &item.variants {
                self.read(
                    &format!("{}::{}", item.ident, variant.ident),
                    &variant.attrs,
                    &variant.fields,
                );
            }
        }
        syn::visit::visit_item_enum(self, item);
    }
}

impl ErrorTypes {
    /// Notes the field of the struct or variant `error` that thiserror would return from `source()`.
    fn read(&mut self, error: &str, attrs: &[syn::Attribute], fields: &syn::Fields) {
        let transparent = attrs.iter().any(is_transparent);
        for (index, field) in fields.iter().enumerate() {
            let marked = field
                .attrs
                .iter()
                .filter_map(|attr| attr.path().get_ident())
                .find(|ident| *ident == "source" || (!transparent && *ident == "from"));
            let named = field
                .ident
                .as_ref()
                .filter(|ident| !transparent && ident.unraw() == "source");
            let Some(at) = marked.or(named) else {
                continue;
            };
            let line = at.span().start().line;
            self.returned.push(Returned {
                line,
                error: error.to_owned(),
                field: field
                    .ident
                    .as_ref()
                    .map_or_else(|| index.to_string(), |ident| ident.unraw().to_string()),
            });
        }
    }
}

/// Whether `attrs` derive an `Error`, as `thiserror::Error` is derived.
fn derives_error(attrs: &[syn::Attribute]) -> bool {
    attrs
        .iter()
        .filter(|attr| attr.path().is_ident("derive"))
        .any(|attr| {
            let mut error = false;
            attr.parse_nested_meta(|meta| {
                error |= meta
                    .path
                    .segments
                    .last()
                    .is_some_and(|segment| segment.ident == "Error");
                Ok(())
            })
            .is_ok()
                && error
        })
}

fn is_transparent(attr: &syn::Attribute) -> bool {
    attr.path().is_ident("error")
        && attr
            .parse_args::<syn::Ident>()
            .is_ok_and(|ident| ident == "transparent")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn returned(code: &str) -> Vec<(usize, String, String)> {
        let mut visitor = ErrorTypes::default();
        visitor.visit_file(&syn::parse_file(code).unwrap());
        visitor
            .returned
            .into_iter()
            .map(|returned| (returned.line, returned.error, returned.field))
            .collect()
    }

    #[test]
    fn refuses_a_cause_returned_from_source_but_not_one_a_transparent_error_passes_on() {
        let code = r#"#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error(transparent)]
    Inner(#[from] Inner),
    #[error("cannot read: {0}")]
    Read(#[from] std::io::Error),
    #[error("cannot start: {0}")]
    Start(#[source] std::io::Error),
    #[error("cannot keep {path}: {source}")]
    Keep { path: String, source: std::io::Error },
    #[error("cannot keep {path}: {cause}")]
    Kept { path: String, cause: std::io::Error },
}
#[derive(Debug, Error)]
#[error(transparent)]
struct Wrapped(#[from] Box<dyn std::error::Error>);
#[derive(Debug)]
struct Plain {
    source: String,
}
"#;
        assert_eq!(
            returned(code),
            [
                (6, "Failure::Read".to_owned(), "0".to_owned()),
                (8, "Failure::Start".to_owned(), "0".to_owned()),
                (10, "Failure::Keep".to_owned(), "source".to_owned()),
            ]
        );
    }
}
