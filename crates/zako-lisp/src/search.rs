//! Literal search over buffer text. Positions crossing this boundary are char
//! indices; regex byte offsets stay internal.

use regex::{Regex, RegexBuilder};
use zako_core::pos::{CharPos, CharRange};

pub fn find_forward(
    text: &str,
    from: usize,
    needle: &str,
    case_sensitive: bool,
) -> Option<CharRange> {
    let regex = literal_regex(needle, case_sensitive)?;
    let matched = regex.find_at(text, char_to_byte(text, from))?;
    Some(to_char_range(text, matched.start(), matched.end()))
}

pub fn find_backward(
    text: &str,
    before: usize,
    needle: &str,
    case_sensitive: bool,
) -> Option<CharRange> {
    let regex = literal_regex(needle, case_sensitive)?;
    let bound = char_to_byte(text, before);
    let matched = regex.find_iter(&text[..bound]).last()?;
    Some(to_char_range(text, matched.start(), matched.end()))
}

fn literal_regex(needle: &str, case_sensitive: bool) -> Option<Regex> {
    if needle.is_empty() {
        return None;
    }
    RegexBuilder::new(&regex::escape(needle))
        .case_insensitive(!case_sensitive)
        .build()
        .ok()
}

fn char_to_byte(text: &str, char_index: usize) -> usize {
    text.char_indices()
        .nth(char_index)
        .map(|(byte, _)| byte)
        .unwrap_or(text.len())
}

fn byte_to_char(text: &str, byte_index: usize) -> usize {
    text[..byte_index].chars().count()
}

fn to_char_range(text: &str, start: usize, end: usize) -> CharRange {
    CharRange::new(
        CharPos::new(byte_to_char(text, start)),
        CharPos::new(byte_to_char(text, end)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(start: usize, end: usize) -> Option<CharRange> {
        Some(CharRange::new(CharPos::new(start), CharPos::new(end)))
    }

    #[test]
    fn finds_literal_text_in_both_directions() {
        let text = "hello world";
        assert_eq!(find_forward(text, 0, "world", true), range(6, 11));
        assert_eq!(find_forward(text, 7, "world", true), None);
        assert_eq!(find_backward(text, 11, "world", true), range(6, 11));
        assert_eq!(find_backward(text, 6, "world", true), None);
    }

    #[test]
    fn respects_case_sensitivity() {
        let text = "Foo foo ÉCLAIR éclair";
        assert_eq!(find_forward(text, 0, "foo", false), range(0, 3));
        assert_eq!(find_forward(text, 0, "foo", true), range(4, 7));
        assert_eq!(find_forward(text, 0, "éclair", false), range(8, 14));
        assert_eq!(find_forward(text, 0, "éclair", true), range(15, 21));
    }

    #[test]
    fn returns_char_offsets_for_wide_text() {
        let text = "你好世界你好";
        assert_eq!(find_forward(text, 0, "你好", true), range(0, 2));
        assert_eq!(find_forward(text, 1, "你好", true), range(4, 6));
        assert_eq!(find_backward(text, 6, "你好", true), range(4, 6));

        let emoji = "a😀b😀c";
        assert_eq!(find_forward(emoji, 2, "😀", true), range(3, 4));
        assert_eq!(find_backward(emoji, 4, "😀", true), range(3, 4));
    }

    #[test]
    fn forward_can_find_overlapping_matches() {
        let text = "aaa";
        assert_eq!(find_forward(text, 1, "aa", true), range(1, 3));
    }

    #[test]
    fn backward_uses_non_overlapping_matches() {
        let text = "aaa";
        assert_eq!(find_backward(text, 3, "aa", true), range(0, 2));
        assert_eq!(find_backward(text, 2, "aa", true), range(0, 2));
    }

    #[test]
    fn empty_or_missing_queries_find_nothing() {
        assert_eq!(find_forward("abc", 0, "", true), None);
        assert_eq!(find_backward("abc", 3, "", true), None);
        assert_eq!(find_forward("abc", 0, "z", true), None);
    }

    #[test]
    fn clamps_positions_past_the_end() {
        let text = "abc";
        assert_eq!(find_forward(text, 99, "a", true), None);
        assert_eq!(find_backward(text, 99, "a", true), range(0, 1));
    }
}
