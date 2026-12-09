//! Literal and regexp search over buffer text. Positions crossing this
//! boundary are char indices; regex byte offsets stay internal.

use regex::{Regex, RegexBuilder};
use zako_core::pos::{CharPos, CharRange};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchMode {
    Literal,
    Regexp,
}

pub fn find_forward(
    text: &str,
    from: usize,
    pattern: &str,
    case_sensitive: bool,
    mode: SearchMode,
) -> Result<Option<CharRange>, regex::Error> {
    let Some(regex) = compile(pattern, case_sensitive, mode)? else {
        return Ok(None);
    };
    let Some(matched) = regex.find_at(text, char_to_byte(text, from)) else {
        return Ok(None);
    };
    Ok(Some(to_char_range(text, matched.start(), matched.end())))
}

pub fn find_backward(
    text: &str,
    before: usize,
    pattern: &str,
    case_sensitive: bool,
    mode: SearchMode,
) -> Result<Option<CharRange>, regex::Error> {
    let Some(regex) = compile(pattern, case_sensitive, mode)? else {
        return Ok(None);
    };
    let bound = char_to_byte(text, before);
    let matched = regex
        .find_iter(&text[..bound])
        .filter(|matched| !(matched.start() == matched.end() && matched.end() == bound))
        .last();
    Ok(matched.map(|matched| to_char_range(text, matched.start(), matched.end())))
}

/// Capture groups for the match that starts exactly at `start` and ends at
/// `end`. Returns `None` when the pattern no longer matches that exact range.
pub fn groups_at(
    text: &str,
    start: usize,
    end: usize,
    pattern: &str,
    case_sensitive: bool,
) -> Result<Option<Vec<String>>, regex::Error> {
    let Some(regex) = compile(pattern, case_sensitive, SearchMode::Regexp)? else {
        return Ok(None);
    };
    let start_byte = char_to_byte(text, start);
    let end_byte = char_to_byte(text, end);
    let Some(captures) = regex.captures_at(text, start_byte) else {
        return Ok(None);
    };
    let Some(full) = captures.get(0) else {
        return Ok(None);
    };
    if full.start() != start_byte || full.end() != end_byte {
        return Ok(None);
    }
    Ok(Some(
        (0..captures.len())
            .map(|index| {
                captures
                    .get(index)
                    .map(|matched| matched.as_str().to_string())
                    .unwrap_or_default()
            })
            .collect(),
    ))
}

fn compile(
    pattern: &str,
    case_sensitive: bool,
    mode: SearchMode,
) -> Result<Option<Regex>, regex::Error> {
    if pattern.is_empty() {
        return Ok(None);
    }
    let source = match mode {
        SearchMode::Literal => regex::escape(pattern),
        SearchMode::Regexp => pattern.to_string(),
    };
    RegexBuilder::new(&source)
        .case_insensitive(!case_sensitive)
        .build()
        .map(Some)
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

    fn literal(text: &str, from: usize, pattern: &str, case: bool) -> Option<CharRange> {
        find_forward(text, from, pattern, case, SearchMode::Literal).unwrap()
    }

    fn regexp(text: &str, from: usize, pattern: &str, case: bool) -> Option<CharRange> {
        find_forward(text, from, pattern, case, SearchMode::Regexp).unwrap()
    }

    fn backward(text: &str, before: usize, pattern: &str, mode: SearchMode) -> Option<CharRange> {
        find_backward(text, before, pattern, true, mode).unwrap()
    }

    #[test]
    fn finds_literal_text_in_both_directions() {
        let text = "hello world";
        assert_eq!(literal(text, 0, "world", true), range(6, 11));
        assert_eq!(literal(text, 7, "world", true), None);
        assert_eq!(
            backward(text, 11, "world", SearchMode::Literal),
            range(6, 11)
        );
        assert_eq!(backward(text, 6, "world", SearchMode::Literal), None);
    }

    #[test]
    fn respects_case_sensitivity() {
        let text = "Foo foo ÉCLAIR éclair";
        assert_eq!(literal(text, 0, "foo", false), range(0, 3));
        assert_eq!(literal(text, 0, "foo", true), range(4, 7));
        assert_eq!(literal(text, 0, "éclair", false), range(8, 14));
        assert_eq!(literal(text, 0, "éclair", true), range(15, 21));
    }

    #[test]
    fn returns_char_offsets_for_wide_text() {
        let text = "你好世界你好";
        assert_eq!(literal(text, 0, "你好", true), range(0, 2));
        assert_eq!(literal(text, 1, "你好", true), range(4, 6));
        assert_eq!(backward(text, 6, "你好", SearchMode::Literal), range(4, 6));

        let emoji = "a😀b😀c";
        assert_eq!(literal(emoji, 2, "😀", true), range(3, 4));
        assert_eq!(backward(emoji, 4, "😀", SearchMode::Literal), range(3, 4));
    }

    #[test]
    fn forward_can_find_overlapping_matches() {
        let text = "aaa";
        assert_eq!(literal(text, 1, "aa", true), range(1, 3));
    }

    #[test]
    fn backward_uses_non_overlapping_matches() {
        let text = "aaa";
        assert_eq!(backward(text, 3, "aa", SearchMode::Literal), range(0, 2));
        assert_eq!(backward(text, 2, "aa", SearchMode::Literal), range(0, 2));
    }

    #[test]
    fn empty_or_missing_queries_find_nothing() {
        assert_eq!(literal("abc", 0, "", true), None);
        assert_eq!(backward("abc", 3, "", SearchMode::Literal), None);
        assert_eq!(literal("abc", 0, "z", true), None);
    }

    #[test]
    fn clamps_positions_past_the_end() {
        let text = "abc";
        assert_eq!(literal(text, 99, "a", true), None);
        assert_eq!(backward(text, 99, "a", SearchMode::Literal), range(0, 1));
    }

    #[test]
    fn literal_mode_does_not_interpret_regex_syntax() {
        let text = "axb a.b";
        assert_eq!(literal(text, 0, "a.b", true), range(4, 7));
        assert_eq!(regexp(text, 0, "a.b", true), range(0, 3));
    }

    #[test]
    fn regexp_finds_patterns_and_reports_invalid_syntax() {
        let text = "alpha 123 beta 456";
        assert_eq!(regexp(text, 0, "[0-9]+", true), range(6, 9));
        assert_eq!(
            backward(text, 18, "[0-9]+", SearchMode::Regexp),
            range(15, 18)
        );
        assert!(find_forward(text, 0, "(", true, SearchMode::Regexp).is_err());
        assert!(find_backward(text, 18, "(", true, SearchMode::Regexp).is_err());
    }

    #[test]
    fn regexp_case_folding_matches_unicode() {
        let text = "Éclair éclair";
        assert_eq!(regexp(text, 0, "éclair", false), range(0, 6));
        assert_eq!(regexp(text, 0, "éclair", true), range(7, 13));
    }

    #[test]
    fn zero_width_forward_matches_can_advance() {
        let text = "ab\ncd";
        assert_eq!(regexp(text, 0, "(?m)^", true), range(0, 0));
        assert_eq!(regexp(text, 1, "(?m)^", true), range(3, 3));
    }

    #[test]
    fn captures_groups_at_an_exact_match() {
        let text = "a1 b2";
        assert_eq!(
            groups_at(text, 0, 2, "([a-z])([0-9])", true).unwrap(),
            Some(vec!["a1".to_string(), "a".to_string(), "1".to_string()])
        );
        assert_eq!(
            groups_at(text, 3, 5, "([a-z])([0-9])", true).unwrap(),
            Some(vec!["b2".to_string(), "b".to_string(), "2".to_string()])
        );
        assert_eq!(groups_at(text, 1, 2, "([a-z])([0-9])", true).unwrap(), None);
    }

    #[test]
    fn captures_leave_unmatched_optional_groups_empty() {
        assert_eq!(
            groups_at("a", 0, 1, "(a)(b)?", true).unwrap(),
            Some(vec!["a".to_string(), "a".to_string(), String::new()])
        );
    }

    #[test]
    fn captures_report_invalid_regexp() {
        assert!(groups_at("a", 0, 1, "(", true).is_err());
    }

    #[test]
    fn backward_skips_an_empty_match_at_the_bound() {
        let text = "ab\ncd";
        assert_eq!(backward(text, 3, "(?m)^", SearchMode::Regexp), range(0, 0));
        assert_eq!(backward(text, 0, "(?m)^", SearchMode::Regexp), None);
    }
}
