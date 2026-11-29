/// How much of a command's output the agent is shown: its end, where a failure is usually reported.
const SHOWN_BYTES: usize = 16 * 1024;

/// The last [`SHOWN_BYTES`] of `output` as text, saying how many bytes came before them.
pub(crate) fn tail(output: &[u8]) -> String {
    let Some(cut) = output.len().checked_sub(SHOWN_BYTES).filter(|cut| *cut > 0) else {
        return String::from_utf8_lossy(output).into_owned();
    };
    format!(
        "[the first {cut} bytes are not shown]\n{}",
        String::from_utf8_lossy(&output[cut..])
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_output_keeps_its_end_and_says_what_was_cut() {
        assert_eq!(tail(b"short"), "short");
        let mut long = vec![b'x'; 10];
        long.extend(vec![b'z'; SHOWN_BYTES]);
        let shown = tail(&long);
        assert!(shown.starts_with("[the first 10 bytes are not shown]\nzzz"));
        assert!(!shown.contains('x'));
    }
}
