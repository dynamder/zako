//! Small helpers shared by the tree-sitter consumers.

use std::cell::RefCell;
use std::collections::HashMap;

use tree_sitter::{Node, Tree};
use zako_core::pos::{BytePos, CharPos, CharRange};

const LINE_CHECKPOINT_CHARS: usize = 64;

/// Char index → UTF-8 byte offset, clamped to the end of `text`.
pub(crate) fn byte_of(text: &str, char_pos: CharPos) -> BytePos {
    BytePos::new(
        text.char_indices()
            .nth(char_pos.get())
            .map(|(byte, _)| byte)
            .unwrap_or(text.len()),
    )
}

/// UTF-8 byte offset → char index, clamped to the end of `text`.
pub(crate) fn char_of(text: &str, byte: BytePos) -> CharPos {
    CharPos::new(text[..byte.get().min(text.len())].chars().count())
}

pub(crate) fn is_comment(node: Node) -> bool {
    matches!(
        node.kind(),
        "comment" | "block_comment" | "sexp_comment" | "directive"
    )
}

pub(crate) fn is_container(node: Node) -> bool {
    matches!(node.kind(), "list" | "vector")
}

/// Named children, skipping comments and datum comments.
pub(crate) fn forms(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|child| !is_comment(*child))
        .collect()
}

/// Byte/char conversion backed by line starts.
///
/// `byte_of` and `char_of` are linear scans, which is fine for a handful of
/// positions but quadratic when a consumer converts one position per tree node.
/// Build one of these when a whole tree is walked.
pub(crate) struct CharIndex<'a> {
    text: &'a str,
    line_bytes: Vec<usize>,
    line_chars: Vec<usize>,
    total_chars: usize,
    line_maps: RefCell<HashMap<usize, Vec<(usize, usize)>>>,
}

impl<'a> CharIndex<'a> {
    pub(crate) fn new(text: &'a str) -> Self {
        let mut line_bytes = vec![0];
        let mut line_chars = vec![0];
        let mut chars = 0;
        for (byte, character) in text.char_indices() {
            chars += 1;
            if character == '\n' {
                line_bytes.push(byte + 1);
                line_chars.push(chars);
            }
        }
        Self {
            text,
            line_bytes,
            line_chars,
            total_chars: chars,
            line_maps: RefCell::new(HashMap::new()),
        }
    }

    fn line_slice(&self, line: usize) -> &'a str {
        let start = self.line_bytes[line];
        let end = self
            .line_bytes
            .get(line + 1)
            .copied()
            .unwrap_or(self.text.len());
        &self.text[start..end]
    }

    fn line_char_len(&self, line: usize) -> usize {
        self.line_chars
            .get(line + 1)
            .copied()
            .unwrap_or(self.total_chars)
            - self.line_chars[line]
    }

    fn line_is_ascii(&self, line: usize) -> bool {
        let start = self.line_bytes[line];
        let end = self
            .line_bytes
            .get(line + 1)
            .copied()
            .unwrap_or(self.text.len());
        end - start == self.line_char_len(line)
    }

    fn checkpoints_for(&self, line_text: &str) -> Vec<(usize, usize)> {
        let mut checkpoints = vec![(0, 0)];
        for (chars, (offset, _)) in line_text.char_indices().enumerate() {
            if chars > 0 && chars % LINE_CHECKPOINT_CHARS == 0 {
                checkpoints.push((offset, chars));
            }
        }
        checkpoints
    }

    pub(crate) fn char_of(&self, byte: usize) -> CharPos {
        let byte = byte.min(self.text.len());
        let line = self
            .line_bytes
            .partition_point(|start| *start <= byte)
            .saturating_sub(1);
        let start = self.line_bytes[line];
        let mut relative = byte - start;
        if self.line_is_ascii(line) {
            return CharPos::new(self.line_chars[line] + relative);
        }
        let line_text = self.line_slice(line);
        while relative > 0 && !line_text.is_char_boundary(relative) {
            relative -= 1;
        }
        let mut maps = self.line_maps.borrow_mut();
        let checkpoints = maps
            .entry(line)
            .or_insert_with(|| self.checkpoints_for(line_text));
        let index = checkpoints
            .partition_point(|(offset, _)| *offset <= relative)
            .saturating_sub(1);
        let (base_offset, base_chars) = checkpoints[index];
        let count = base_chars + line_text[base_offset..relative].chars().count();
        drop(maps);
        CharPos::new(self.line_chars[line] + count)
    }

    pub(crate) fn byte_of(&self, pos: CharPos) -> BytePos {
        let pos = pos.get().min(self.total_chars);
        let line = self
            .line_chars
            .partition_point(|start| *start <= pos)
            .saturating_sub(1);
        let start = self.line_bytes[line];
        let line_text = self.line_slice(line);
        let relative = if self.line_is_ascii(line) {
            (pos.saturating_sub(self.line_chars[line])).min(line_text.len())
        } else {
            let relative_chars = (pos - self.line_chars[line]).min(self.line_char_len(line));
            let mut maps = self.line_maps.borrow_mut();
            let checkpoints = maps
                .entry(line)
                .or_insert_with(|| self.checkpoints_for(line_text));
            let index = checkpoints
                .partition_point(|(_, chars)| *chars <= relative_chars)
                .saturating_sub(1);
            let (base_offset, base_chars) = checkpoints[index];
            line_text[base_offset..]
                .char_indices()
                .nth(relative_chars - base_chars)
                .map(|(offset, _)| base_offset + offset)
                .unwrap_or(line_text.len())
        };
        BytePos::new(start + relative)
    }
}

/// Smallest named node containing `byte`, inclusive of both ends.
pub(crate) fn deepest_named<'tree>(node: Node<'tree>, byte: BytePos) -> Option<Node<'tree>> {
    if byte.get() < node.start_byte() || byte.get() > node.end_byte() {
        return None;
    }
    let mut current = node;
    loop {
        let mut next = None;
        let mut cursor = current.walk();
        for child in current.named_children(&mut cursor) {
            if child.start_byte() <= byte.get() && byte.get() <= child.end_byte() {
                next = Some(child);
            }
        }
        match next {
            Some(child) => current = child,
            None => return Some(current),
        }
    }
}

/// Top-level forms, skipping comments and datum comments.
pub(crate) fn top_level_forms(tree: &Tree) -> Vec<Node<'_>> {
    forms(tree.root_node())
}

/// Char range → owned text. Used by query consumers that expose capture text.
pub(crate) fn text_slice(text: &str, range: CharRange) -> String {
    text.chars()
        .skip(range.start.get())
        .take(range.end.get().saturating_sub(range.start.get()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn char_index_round_trips_multibyte_and_line_boundaries() {
        let text = "ab\né中🙂\nlast\n";
        let index = CharIndex::new(text);
        let total = text.chars().count();
        assert_eq!(index.char_of(text.len()), CharPos::new(total));
        assert_eq!(index.byte_of(CharPos::new(total)), BytePos::new(text.len()));
        for (char_pos, (byte, _)) in text.char_indices().enumerate() {
            assert_eq!(
                index.byte_of(CharPos::new(char_pos)),
                BytePos::new(byte),
                "byte_of({char_pos})"
            );
            assert_eq!(
                index.char_of(byte),
                CharPos::new(char_pos),
                "char_of({byte})"
            );
        }
        let newline = text.find('\n').expect("newline");
        assert_eq!(index.char_of(newline + 1), CharPos::new(3));
        assert_eq!(index.byte_of(CharPos::new(3)), BytePos::new(newline + 1));
    }

    #[test]
    fn char_index_checkpoints_match_on_a_long_mixed_line() {
        let text = format!("{}tail\nshort", "é中🙂a".repeat(40));
        let index = CharIndex::new(text.as_str());
        let total = text.chars().count();
        for (char_pos, (byte, _)) in text.char_indices().enumerate() {
            assert_eq!(index.char_of(byte), CharPos::new(char_pos));
            assert_eq!(index.byte_of(CharPos::new(char_pos)), BytePos::new(byte));
        }
        assert_eq!(index.byte_of(CharPos::new(total)), BytePos::new(text.len()));
        assert_eq!(index.char_of(text.len()), CharPos::new(total));
        assert!(index.line_maps.borrow().contains_key(&0));
    }

    #[test]
    fn char_index_keeps_ascii_lines_scan_free() {
        let text = "a".repeat(100_000);
        let index = CharIndex::new(text.as_str());
        for byte in [0, 1, 64, 63_999, 99_999, 100_000] {
            assert_eq!(index.char_of(byte), CharPos::new(byte));
            assert_eq!(index.byte_of(CharPos::new(byte)), BytePos::new(byte));
        }
        assert!(index.line_maps.borrow().is_empty());
    }

    #[test]
    fn char_index_clamps_out_of_bounds_and_empty_text() {
        let empty = CharIndex::new("");
        assert_eq!(empty.char_of(0), CharPos::ZERO);
        assert_eq!(empty.char_of(99), CharPos::ZERO);
        assert_eq!(empty.byte_of(CharPos::ZERO), BytePos::ZERO);
        assert_eq!(empty.byte_of(CharPos::new(99)), BytePos::new(0));

        let text = "é\nx";
        let index = CharIndex::new(text);
        let total = text.chars().count();
        assert_eq!(index.char_of(usize::MAX), CharPos::new(total));
        assert_eq!(
            index.byte_of(CharPos::new(usize::MAX)),
            BytePos::new(text.len())
        );
        assert_eq!(index.char_of(1), CharPos::ZERO);
    }
}
