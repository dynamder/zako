//! Small helpers shared by the tree-sitter consumers.

use tree_sitter::{Node, Tree};
use zako_core::pos::{BytePos, CharPos, CharRange};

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
        }
    }

    pub(crate) fn char_of(&self, byte: usize) -> CharPos {
        let byte = byte.min(self.text.len());
        let line = self
            .line_bytes
            .partition_point(|start| *start <= byte)
            .saturating_sub(1);
        let start = self.line_bytes[line];
        CharPos::new(self.line_chars[line] + self.text[start..byte].chars().count())
    }

    pub(crate) fn byte_of(&self, pos: CharPos) -> BytePos {
        let line = self
            .line_chars
            .partition_point(|start| *start <= pos.get())
            .saturating_sub(1);
        let start = self.line_bytes[line];
        let byte = self.text[start..]
            .char_indices()
            .nth(pos.get() - self.line_chars[line])
            .map(|(offset, _)| start + offset)
            .unwrap_or(self.text.len());
        BytePos::new(byte)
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
