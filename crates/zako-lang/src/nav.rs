//! Language-agnostic structural navigation.
//!
//! All functions work on named nodes only: no grammar-specific kinds appear
//! here, so a new language gets navigation for free. Ranges are returned in
//! char indices, matching the rest of the editor.

use tree_sitter::{Node, Tree};
use zako_core::pos::{BytePos, CharPos};

use crate::tree::{byte_of, char_of, deepest_named};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeRange {
    pub start: CharPos,
    pub end: CharPos,
}

/// Smallest named node containing `char_pos`.
pub fn node_at(tree: &Tree, text: &str, char_pos: CharPos) -> Option<NodeRange> {
    let byte = byte_of(text, char_pos);
    let node = deepest_named(tree.root_node(), byte)?;
    Some(range_of(text, node))
}

/// Parent of the smallest named node containing `char_pos`.
pub fn parent(tree: &Tree, text: &str, char_pos: CharPos) -> Option<NodeRange> {
    parent_with_root(tree, text, char_pos).map(|(range, _)| range)
}

/// Parent range plus whether that parent is the root `program` node.
pub fn parent_with_root(tree: &Tree, text: &str, char_pos: CharPos) -> Option<(NodeRange, bool)> {
    let byte = byte_of(text, char_pos);
    let root = tree.root_node();
    let node = deepest_named(root, byte)?;
    node.parent()
        .map(|parent| (range_of(text, parent), parent.id() == root.id()))
}

/// Grammar kind of the smallest named node containing `char_pos`.
pub fn kind_at(tree: &Tree, text: &str, char_pos: CharPos) -> Option<String> {
    let byte = byte_of(text, char_pos);
    let node = deepest_named(tree.root_node(), byte)?;
    Some(node.kind().to_string())
}

/// Move forward over the next named node; returns the new char position.
///
/// At the start of a node this moves over the whole node, so repeated calls
/// walk sibling forms rather than individual tokens.
pub fn forward(tree: &Tree, text: &str, char_pos: CharPos) -> Option<CharPos> {
    let byte = byte_of(text, char_pos);
    let root = tree.root_node();
    if byte.get() >= root.end_byte() {
        return None;
    }
    let node = deepest_named(root, byte).unwrap_or(root);
    if node.start_byte() == byte.get() {
        return Some(char_of(text, BytePos::new(node.end_byte())));
    }
    if node.end_byte() == byte.get() {
        return next_after(node, byte).map(|next| char_of(text, BytePos::new(next.end_byte())));
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.start_byte() >= byte.get() {
            return Some(char_of(text, BytePos::new(child.end_byte())));
        }
    }
    Some(char_of(text, BytePos::new(node.end_byte())))
}

/// First named node starting at or after `byte`, looking in siblings and then
/// in the ancestors' siblings.
fn next_after<'tree>(node: Node<'tree>, byte: BytePos) -> Option<Node<'tree>> {
    let mut current = node;
    loop {
        let parent = current.parent()?;
        let mut cursor = parent.walk();
        for sibling in parent.named_children(&mut cursor) {
            if sibling.start_byte() >= byte.get() {
                return Some(sibling);
            }
        }
        current = parent;
    }
}

/// Move backward to the start of the previous named node.
pub fn backward(tree: &Tree, text: &str, char_pos: CharPos) -> Option<CharPos> {
    let byte = byte_of(text, char_pos);
    if byte == BytePos::ZERO {
        return None;
    }
    let root = tree.root_node();
    // Sitting exactly on a node's end means "before that node".
    if let Some(node) = deepest_named(root, byte)
        && node.id() != root.id()
        && node.end_byte() == byte.get()
        && node.start_byte() < byte.get()
    {
        return Some(char_of(text, BytePos::new(node.start_byte())));
    }
    let mut best: Option<Node> = None;
    last_ending_before(root, byte, &mut best);
    best.map(|node| char_of(text, BytePos::new(node.start_byte())))
}

fn last_ending_before<'tree>(node: Node<'tree>, byte: BytePos, best: &mut Option<Node<'tree>>) {
    if node.start_byte() >= byte.get() {
        return;
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.end_byte() <= byte.get() {
            *best = Some(child);
        }
        last_ending_before(child, byte, best);
    }
}

fn range_of(text: &str, node: Node) -> NodeRange {
    NodeRange {
        start: char_of(text, BytePos::new(node.start_byte())),
        end: char_of(text, BytePos::new(node.end_byte())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::Document;

    const SOURCE: &str = "(define (f x)\n  (+ x 1))\n";

    fn tree() -> Tree {
        let profile = crate::scheme::profile();
        let mut document = Document::new(profile.grammar.language(), profile.id).expect("document");
        document.reparse(SOURCE, 1).expect("tree").clone()
    }

    fn index_of(needle: &str) -> CharPos {
        CharPos::new(SOURCE[..SOURCE.find(needle).unwrap()].chars().count())
    }

    #[test]
    fn node_at_finds_the_innermost_node() {
        let tree = tree();
        let range = node_at(&tree, SOURCE, index_of("x 1")).expect("node");
        assert_eq!(
            &SOURCE[char_slice(SOURCE, range.start)..char_slice(SOURCE, range.end)],
            "x"
        );
    }

    #[test]
    fn parent_moves_out_one_level() {
        let tree = tree();
        let range = parent(&tree, SOURCE, index_of("x 1")).expect("parent");
        let text = &SOURCE[char_slice(SOURCE, range.start)..char_slice(SOURCE, range.end)];
        assert_eq!(text, "(+ x 1)");
    }

    #[test]
    fn forward_from_the_first_line_skips_the_whole_form() {
        let tree = tree();
        let start = forward(&tree, SOURCE, CharPos::ZERO).expect("forward");
        assert_eq!(
            &SOURCE[..char_slice(SOURCE, start)],
            "(define (f x)\n  (+ x 1))"
        );
    }

    #[test]
    fn backward_from_the_end_lands_on_the_last_token() {
        let tree = tree();
        let end = CharPos::new(SOURCE.chars().count());
        assert_eq!(backward(&tree, SOURCE, end), Some(CharPos::new(21)));
    }

    #[test]
    fn forward_at_a_form_end_continues_with_the_next_node() {
        let tree = tree();
        let moved = forward(&tree, "(a b) c", CharPos::new(5)).expect("forward");
        assert_eq!(&"(a b) c"[..moved.get()], "(a b) c");
    }

    #[test]
    fn navigation_terminates_at_the_document_edges() {
        let tree = tree();
        assert_eq!(
            forward(&tree, SOURCE, CharPos::new(SOURCE.chars().count())),
            None
        );
        assert_eq!(backward(&tree, SOURCE, CharPos::ZERO), None);
    }

    #[test]
    fn kinds_are_reported_without_matching_on_them() {
        let tree = tree();
        assert_eq!(
            kind_at(&tree, SOURCE, index_of("define")).as_deref(),
            Some("symbol")
        );
    }

    #[test]
    fn parent_reports_the_root_for_a_top_level_form() {
        let tree = tree();
        let (range, is_root) = parent_with_root(&tree, SOURCE, CharPos::ZERO).expect("parent");
        assert!(is_root);
        assert_eq!(range.start, CharPos::ZERO);
        assert_eq!(range.end, CharPos::new(SOURCE.chars().count()));
    }

    fn char_slice(text: &str, char_index: CharPos) -> usize {
        text.char_indices()
            .nth(char_index.get())
            .map(|(byte, _)| byte)
            .unwrap_or(text.len())
    }
}
