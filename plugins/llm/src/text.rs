//! Pure helpers of the generation loop: text from token bytes, stop strings, common prefixes.

/// The number of leading elements two token sequences share.
pub(crate) fn common_prefix(a: &[i32], b: &[i32]) -> usize {
    a.iter().zip(b).take_while(|(a, b)| a == b).count()
}

/// Joins token bytes into text. One character can span several tokens, so an incomplete tail is
/// held back. Bytes that can never become a character turn into U+FFFD.
#[derive(Default)]
pub(crate) struct Utf8Assembler {
    pending: Vec<u8>,
}

impl Utf8Assembler {
    /// Adds bytes and returns the text that is complete now.
    pub(crate) fn push(&mut self, bytes: &[u8]) -> String {
        self.pending.extend_from_slice(bytes);
        let mut out = String::new();
        loop {
            match std::str::from_utf8(&self.pending) {
                Ok(text) => {
                    out.push_str(text);
                    self.pending.clear();
                    return out;
                }
                Err(error) => {
                    let valid = error.valid_up_to();
                    out.push_str(&String::from_utf8_lossy(&self.pending[..valid]));
                    let Some(invalid) = error.error_len() else {
                        self.pending.drain(..valid);
                        return out;
                    };
                    out.push(char::REPLACEMENT_CHARACTER);
                    self.pending.drain(..valid + invalid);
                }
            }
        }
    }

    /// The text of an incomplete tail, for the end of a generation.
    pub(crate) fn finish(&mut self) -> String {
        let tail = String::from_utf8_lossy(&self.pending).into_owned();
        self.pending.clear();
        tail
    }
}

/// Looks for stop strings in streamed text. Text that may be the start of one is held back.
pub(crate) struct StopMatcher {
    stops: Vec<String>,
    held: String,
}

impl StopMatcher {
    pub(crate) fn new(stops: Vec<String>) -> Self {
        Self {
            stops: stops.into_iter().filter(|stop| !stop.is_empty()).collect(),
            held: String::new(),
        }
    }

    /// Adds text. Returns what can be shown, and whether a stop string was found: the text then
    /// ends just before it.
    pub(crate) fn push(&mut self, text: &str) -> (String, bool) {
        self.held.push_str(text);
        let found = self
            .stops
            .iter()
            .filter_map(|stop| self.held.find(stop.as_str()))
            .min();
        if let Some(at) = found {
            self.held.truncate(at);
            return (std::mem::take(&mut self.held), true);
        }
        let keep = self
            .held
            .char_indices()
            .map(|(at, _)| at)
            .find(|&at| {
                self.stops
                    .iter()
                    .any(|stop| stop.starts_with(&self.held[at..]))
            })
            .unwrap_or(self.held.len());
        let rest = self.held.split_off(keep);
        (std::mem::replace(&mut self.held, rest), false)
    }

    /// The held text, for the end of a generation.
    pub(crate) fn finish(&mut self) -> String {
        std::mem::take(&mut self.held)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_split_over_pieces_appears_once_complete() {
        let text = "a\u{e9}\u{1f980}z";
        for size in 1..=text.len() {
            let mut assembler = Utf8Assembler::default();
            let mut out = String::new();
            for piece in text.as_bytes().chunks(size) {
                let part = assembler.push(piece);
                assert!(!part.contains(char::REPLACEMENT_CHARACTER));
                out.push_str(&part);
            }
            assert_eq!(out, text, "piece size {size}");
            assert_eq!(assembler.finish(), "");
        }
    }

    #[test]
    fn invalid_bytes_are_replaced_and_do_not_block_later_text() {
        let mut assembler = Utf8Assembler::default();
        assert_eq!(assembler.push(b"a\xffb"), "a\u{fffd}b");
        assert_eq!(assembler.push(b"\xf0\x9f"), "");
        assert_eq!(assembler.push(b"c"), "\u{fffd}c");
        assert_eq!(assembler.push(b"\xe2\x82"), "");
        assert_eq!(assembler.finish(), "\u{fffd}");
    }

    #[test]
    fn a_stop_string_split_over_pieces_truncates() {
        let mut matcher = StopMatcher::new(vec!["END".into(), String::new()]);
        assert_eq!(matcher.push("one E"), ("one ".into(), false));
        assert_eq!(matcher.push("N"), (String::new(), false));
        assert_eq!(matcher.push("d E"), ("ENd ".into(), false));
        assert_eq!(matcher.push("ND tail"), (String::new(), true));
    }

    #[test]
    fn the_earliest_stop_string_wins_and_held_text_is_returned_at_the_end() {
        let mut matcher = StopMatcher::new(vec!["zz".into(), "b".into()]);
        assert_eq!(matcher.push("abzz"), ("a".into(), true));
        let mut matcher = StopMatcher::new(vec!["\u{e9}\u{e9}".into()]);
        assert_eq!(matcher.push("x\u{e9}"), ("x".into(), false));
        assert_eq!(matcher.finish(), "\u{e9}");
    }

    #[test]
    fn common_prefix_counts_leading_matches() {
        assert_eq!(common_prefix(&[1, 2, 3], &[1, 2, 4, 5]), 2);
        assert_eq!(common_prefix(&[1, 2], &[1, 2, 3]), 2);
        assert_eq!(common_prefix(&[1], &[2]), 0);
        assert_eq!(common_prefix(&[], &[2]), 0);
    }
}
