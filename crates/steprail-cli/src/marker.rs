//! The markers Steprail leaves in what it writes to Multica, by which it tells its own writing
//! apart and reads back what it recorded there: a `steprail` code block holding one line, the
//! marker's kind and its `key=value` fields. Each kind owns its fields and their version.

/// The line that opens a marker block.
pub(crate) const OPENING: &str = "```steprail";
/// The line that closes it.
const CLOSING: &str = "```";

/// A marker block of `kind` holding `fields`, ending with a newline.
pub(crate) fn block(kind: &str, fields: &str) -> String {
    format!("{OPENING}\n{kind} {fields}\n{CLOSING}\n")
}

/// A marker block among a text's lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Found<'a> {
    /// The index of its opening line.
    pub(crate) opening: usize,
    pub(crate) fields: &'a str,
    /// Whether the line after its marker closes it.
    pub(crate) closed: bool,
}

/// The marker blocks of `kind` among `lines`, in order.
pub(crate) fn find<'a>(lines: &[&'a str], kind: &str) -> Vec<Found<'a>> {
    lines
        .windows(2)
        .enumerate()
        .filter_map(|(opening, pair)| {
            (pair[0] == OPENING)
                .then(|| pair[1].strip_prefix(kind)?.strip_prefix(' '))
                .flatten()
                .map(|fields| Found {
                    opening,
                    fields,
                    closed: lines.get(opening + 2) == Some(&CLOSING),
                })
        })
        .collect()
}

/// The last marker block of `kind` in `content`, closed or not.
pub(crate) fn last<'a>(content: &'a str, kind: &str) -> Option<Found<'a>> {
    let lines: Vec<&'a str> = content.lines().collect();
    find(&lines, kind).pop()
}

/// The value of `key` among a marker's `fields`.
pub(crate) fn field<'a>(fields: &'a str, key: &str) -> Option<&'a str> {
    fields
        .split_whitespace()
        .find_map(|field| field.strip_prefix(key)?.strip_prefix('='))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_is_found_by_its_kind_with_its_fields_and_whether_it_is_closed() {
        let text = format!(
            "plan\n{}{}\n{OPENING}\nother-kind x=1\n{CLOSING}\n{OPENING}\nplan-revision number=3",
            block("plan-revision", "version=0 number=2"),
            "text"
        );
        let lines: Vec<&str> = text.lines().collect();
        let found = find(&lines, "plan-revision");
        assert_eq!(
            found,
            [
                Found {
                    opening: 1,
                    fields: "version=0 number=2",
                    closed: true
                },
                Found {
                    opening: 8,
                    fields: "number=3",
                    closed: false
                },
            ]
        );
        assert_eq!(field(found[0].fields, "number"), Some("2"));
        assert_eq!(field(found[0].fields, "num"), None);
        assert_eq!(find(&lines, "plan"), []);
    }
}
