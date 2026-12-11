//! Grapheme-cluster aware scanning on top of ropey.
//!
//! v1 keeps the cursor and editing operations on Unicode grapheme cluster
//! boundaries. Combining marks and ZWJ sequences must never be split by
//! cursor movement, `delete-backward` or `delete-char`.

use ropey::Rope;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// Maximum number of chars we walk when looking for a cluster boundary.
/// Plain text lines are far below this; a pathological single mega-cluster
/// would just make movement coarser, never corrupt text.
const SCAN_WINDOW: usize = 4096;

fn window_start(rope: &Rope, pos: usize) -> usize {
    let line_start = rope.line_to_char(rope.char_to_line(pos));
    if pos.saturating_sub(line_start) <= SCAN_WINDOW {
        line_start
    } else {
        pos - SCAN_WINDOW
    }
}

/// Start of the grapheme cluster immediately before `pos`.
pub fn prev_boundary(rope: &Rope, pos: usize) -> usize {
    let pos = pos.min(rope.len_chars());
    if pos == 0 {
        return 0;
    }
    let line_start = rope.line_to_char(rope.char_to_line(pos));
    if pos == line_start {
        // The cluster immediately before a line start is the newline that
        // ends the previous line. Return its position: this is the previous
        // line's end (column after the last character), and Backspace at BOL
        // should join the two lines.
        return pos - 1;
    }
    let start = window_start(rope, pos);
    if start == pos {
        return pos;
    }
    let slice: String = rope.slice(start..pos).to_string();
    let mut offset = 0;
    let mut last = start;
    for cluster in slice.graphemes(true) {
        last = start + offset;
        offset += cluster.chars().count();
    }
    last
}

/// Start of the grapheme cluster immediately after `pos`.
pub fn next_boundary(rope: &Rope, pos: usize) -> usize {
    let len = rope.len_chars();
    let pos = pos.min(len);
    if pos >= len {
        return len;
    }
    let line_end = rope.line_to_char((rope.char_to_line(pos) + 1).min(rope.len_lines()));
    let truncated = line_end.saturating_sub(pos) > SCAN_WINDOW;
    let end = if truncated {
        (pos + SCAN_WINDOW).min(len)
    } else {
        line_end
    };
    let slice: String = rope.slice(pos..end).to_string();
    let mut offset = 0;
    for cluster in slice.graphemes(true) {
        if offset > 0 {
            return pos + offset;
        }
        offset += cluster.chars().count();
        if pos + offset >= end {
            // A cluster that ends exactly at a known line/EOF boundary is
            // complete, so report its real end. Only a scan window that was
            // cut short leaves us unable to prove the boundary.
            return if truncated {
                (pos + 1).min(len)
            } else {
                (pos + offset).min(len)
            };
        }
    }
    (pos + 1).min(len)
}

/// Display width (cells) of the text in `line_start..pos`, with tab stops.
pub fn display_column(rope: &Rope, line_start: usize, pos: usize, tab_width: usize) -> usize {
    let pos = pos.min(rope.len_chars()).max(line_start);
    let text: String = rope.slice(line_start..pos).to_string();
    display_width_with_tabs(&text, tab_width)
}

pub fn display_width_with_tabs(text: &str, tab_width: usize) -> usize {
    let tab_width = tab_width.max(1);
    let mut column = 0;
    for grapheme in text.graphemes(true) {
        if grapheme == "\t" {
            column += tab_width - (column % tab_width);
        } else {
            column += UnicodeWidthStr::width(grapheme);
        }
    }
    column
}

/// Drop the last grapheme cluster from `text`.
pub fn drop_last_grapheme(text: &str) -> &str {
    match text.grapheme_indices(true).next_back() {
        Some((index, _)) => &text[..index],
        None => "",
    }
}

/// Char count of the grapheme cluster starting at `pos` (at least one char
/// for a valid position).
pub fn cluster_len(rope: &Rope, pos: usize) -> usize {
    if pos >= rope.len_chars() {
        return 0;
    }
    next_boundary(rope, pos).saturating_sub(pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rope(s: &str) -> Rope {
        Rope::from_str(s)
    }

    #[test]
    fn ascii_boundaries() {
        let r = rope("abc");
        assert_eq!(prev_boundary(&r, 2), 1);
        assert_eq!(next_boundary(&r, 1), 2);
        assert_eq!(prev_boundary(&r, 0), 0);
        assert_eq!(next_boundary(&r, 3), 3);
    }

    #[test]
    fn combining_mark_is_one_cluster() {
        let text = "e\u{301}x";
        let r = rope(text);
        assert_eq!(next_boundary(&r, 0), 2);
        assert_eq!(prev_boundary(&r, 2), 0);
        assert_eq!(next_boundary(&r, 2), 3);
    }

    #[test]
    fn boundaries_cross_lines() {
        let r = rope("ab\ncd");
        // At the start of the second line, the previous cluster is the
        // preceding newline; this is the end of the first line.
        assert_eq!(prev_boundary(&r, 3), 2);
        assert_eq!(next_boundary(&r, 2), 3);
    }

    #[test]
    fn zwj_family_is_one_cluster() {
        let text = "👨‍👩‍👧‍👦a";
        let r = rope(text);
        let family_chars: usize = "👨‍👩‍👧‍👦".chars().count();
        assert_eq!(next_boundary(&r, 0), family_chars);
        assert_eq!(prev_boundary(&r, family_chars), 0);
    }

    #[test]
    fn cluster_reaching_eof_without_newline_is_one_grapheme() {
        let text = "a👨‍👩‍👧‍👦";
        let r = rope(text);
        assert_eq!(next_boundary(&r, 1), text.chars().count());
    }

    #[test]
    fn tabs_and_columns() {
        let r = rope("a\tb");
        assert_eq!(display_column(&r, 0, 1, 8), 1);
        assert_eq!(display_column(&r, 0, 2, 8), 8);
        assert_eq!(display_column(&r, 0, 3, 8), 9);
    }

    #[test]
    fn cjk_display_width() {
        let r = rope("你好世界");
        assert_eq!(display_column(&r, 0, 2, 8), 4);
    }
}
