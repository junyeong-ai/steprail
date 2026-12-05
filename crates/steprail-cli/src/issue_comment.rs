//! The layout every comment Steprail posts on an issue follows, so people can read it where they
//! first meet it: Multica's inbox and OS notifications show a comment's raw text cut to one line.
//! The first line says what happened in plain words, with no Markdown; what someone must do follows
//! it as a quote with a bold label; the body comes after. Long lists fold, which the web shows as a
//! closed section and the mobile app shows open, and are cut to as many entries as a Multica
//! comment holds.

use std::fmt::Write as _;

use steprail_multica::COMMENT_MAX_CHARS;

/// How many entries a list of a comment shows at most: as many as a reader takes in, then fewer
/// as the comment needs, down to none, which leaves only how many there are.
pub(crate) const LIST_LENGTHS: [usize; 4] = [20, 5, 1, 0];

/// What a link to an attached file can grow by, in code points, when the `multica` CLI rewrites it
/// to the address of the uploaded file before posting.
pub(crate) const ATTACHED_ROOM: usize = 512;

/// The longest of [`LIST_LENGTHS`] for which a comment, `length` code points long with its lists
/// cut to that many entries, fits in a Multica comment, or none when no cut is enough: what is left
/// over the limit then is what the comment's author wrote.
pub(crate) fn list_length(length: impl Fn(usize) -> usize) -> usize {
    LIST_LENGTHS
        .into_iter()
        .find(|most| length(*most) <= COMMENT_MAX_CHARS)
        .unwrap_or(0)
}

/// What someone must do about a comment: a label and one sentence per thing.
pub(crate) struct Ask<'a> {
    pub(crate) label: &'a str,
    pub(crate) items: Vec<String>,
}

/// The opening of a comment: its plain `headline`, then each of `asks` that holds anything as a
/// quote of its own, ending with a blank line for the body to follow.
pub(crate) fn opening(headline: &str, asks: &[Ask<'_>]) -> String {
    let mut text = format!("{headline}\n\n");
    for Ask { label, items } in asks {
        match items.as_slice() {
            [] => {}
            [item] => {
                let _ = write!(text, "> **{label}:** {item}\n\n");
            }
            items => {
                let _ = writeln!(text, "> **{label}**");
                for item in items {
                    let _ = writeln!(text, "> - {item}");
                }
                text.push('\n');
            }
        }
    }
    text
}

/// The headline of a comment Steprail puts on another issue only to tell it something. Multica
/// starts no agent for a comment whose first word is `/note`, nor when such a comment is edited,
/// whoever the issue is assigned to; it still notifies the issue's subscribers. Without it, a
/// member's comment that mentions no one starts the agent or squad the issue is assigned to.
pub(crate) fn note(headline: &str) -> String {
    format!("/note {headline}")
}

/// `content` folded under `summary`, ending with a newline. `summary` stands in raw HTML, where
/// Multica's web renders no Markdown and turns an issue key into link syntax it then shows as
/// text, so it holds plain words and no issue key.
pub(crate) fn folded(summary: &str, content: &str) -> String {
    format!(
        "<details>\n<summary>{summary}</summary>\n\n{}\n\n</details>\n",
        content.trim_end()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_headline_comes_first_and_what_to_do_follows_it_as_a_quote() {
        assert_eq!(opening("Did it.", &[]), "Did it.\n\n");
        let one = Ask {
            label: "승인",
            items: vec!["Move it.".to_owned()],
        };
        assert_eq!(
            opening("Did it.", std::slice::from_ref(&one)),
            "Did it.\n\n> **승인:** Move it.\n\n"
        );
        let two = Ask {
            label: "확인할 것",
            items: vec!["One.".to_owned(), "Two.".to_owned()],
        };
        let none = Ask {
            label: "중복",
            items: Vec::new(),
        };
        assert_eq!(
            opening("Did it.", &[two, none, one]),
            "Did it.\n\n> **확인할 것**\n> - One.\n> - Two.\n\n> **승인:** Move it.\n\n"
        );
        assert_eq!(
            folded("Paths", "- `a`\n- `b`\n"),
            "<details>\n<summary>Paths</summary>\n\n- `a`\n- `b`\n\n</details>\n"
        );
    }
}
