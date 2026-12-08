//! Language-agnostic structural navigation.
//!
//! All functions work on named nodes only: no grammar-specific kinds appear
//! here, so a new language gets navigation for free. Ranges are returned in
//! char indices, matching the rest of the editor.

use tree_sitter::{Node, Tree};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeRange {
    pub start: usize,
    pub end: usize,
}

/// Smallest named node containing `char_pos`.
pub fn node_at(tree: &Tree, text: &str, char_pos: usize) -> Option<NodeRange> {
    let byte = byte_of(text, char_pos);
    let node = deepest_named(tree.root_node(), byte)?;
    Some(range_of(text, node))
}

/// Parent of the smallest named node containing `char_pos`.
pub fn parent(tree: &Tree, text: &str, char_pos: usize) -> Option<NodeRange> {
    let byte = byte_of(text, char_pos);
    let node = deepest_named(tree.root_node(), byte)?;
    node.parent().map(|parent| range_of(text, parent))
}

/// Grammar kind of the smallest named node containing `char_pos`.
pub fn kind_at(tree: &Tree, text: &str, char_pos: usize) -> Option<String> {
    let byte = byte_of(text, char_pos);
    let node = deepest_named(tree.root_node(), byte)?;
    Some(node.kind().to_string())
}

/// Move forward over the next named node; returns the new char position.
///
/// At the start of a node this moves over the whole node, so repeated calls
/// walk sibling forms rather than individual tokens.
pub fn forward(tree: &Tree, text: &str, char_pos: usize) -> Option<usize> {
    let byte = byte_of(text, char_pos);
    let root = tree.root_node();
    if byte >= root.end_byte() {
        return None;
    }
    let node = deepest_named(root, byte).unwrap_or(root);
    if node.start_byte() == byte {
        return Some(char_of(text, node.end_byte()));
    }
    if node.end_byte() == byte {
        // At the end of a node: continue with whatever starts next.
        return next_after(node, byte).map(|next| char_of(text, next.end_byte()));
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.start_byte() >= byte {
            return Some(char_of(text, child.end_byte()));
        }
    }
    Some(char_of(text, node.end_byte()))
}

/// First named node starting at or after `byte`, looking in siblings and then
/// in the ancestors' siblings.
fn next_after<'tree>(node: Node<'tree>, byte: usize) -> Option<Node<'tree>> {
    let mut current = node;
    loop {
        let parent = current.parent()?;
        let mut cursor = parent.walk();
        for sibling in parent.named_children(&mut cursor) {
            if sibling.start_byte() >= byte {
                return Some(sibling);
            }
        }
        current = parent;
    }
}

/// Move backward to the start of the previous named node.
pub fn backward(tree: &Tree, text: &str, char_pos: usize) -> Option<usize> {
    let byte = byte_of(text, char_pos);
    if byte == 0 {
        return None;
    }
    let root = tree.root_node();
    // Sitting exactly on a node's end means "before that node".
    if let Some(node) = deepest_named(root, byte) {
        if node.id() != root.id() && node.end_byte() == byte && node.start_byte() < byte {
            return Some(char_of(text, node.start_byte()));
        }
    }
    let mut best: Option<Node> = None;
    last_ending_before(root, byte, &mut best);
    best.map(|node| char_of(text, node.start_byte()))
}

fn last_ending_before<'tree>(node: Node<'tree>, byte: usize, best: &mut Option<Node<'tree>>) {
    if node.start_byte() >= byte {
        return;
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.end_byte() <= byte {
            *best = Some(child);
        }
        last_ending_before(child, byte, best);
    }
}

fn deepest_named<'tree>(node: Node<'tree>, byte: usize) -> Option<Node<'tree>> {
    if byte < node.start_byte() || byte > node.end_byte() {
        return None;
    }
    let mut result = Some(node);
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if child.start_byte() <= byte && byte <= child.end_byte() {
            if let Some(deeper) = deepest_named(child, byte) {
                result = Some(deeper);
            }
        }
    }
    result
}

fn range_of(text: &str, node: Node) -> NodeRange {
    NodeRange {
        start: char_of(text, node.start_byte()),
        end: char_of(text, node.end_byte()),
    }
}

fn byte_of(text: &str, char_pos: usize) -> usize {
    text.char_indices()
        .nth(char_pos)
        .map(|(byte, _)| byte)
        .unwrap_or(text.len())
}

fn char_of(text: &str, byte: usize) -> usize {
    text[..byte.min(text.len())].chars().count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::Document;
    use crate::scheme::LANGUAGE;

    const SOURCE: &str = "(define (f x)\n  (+ x 1))\n";

    fn tree() -> Tree {
        let mut document = Document::new((LANGUAGE.grammar)());
        document.reparse(SOURCE, 1).expect("tree").clone()
    }

    fn index_of(needle: &str) -> usize {
        SOURCE[..SOURCE.find(needle).unwrap()].chars().count()
    }

    #[test]
    fn node_at_finds_the_innermost_node() {
        let tree = tree();
        let range = node_at(&tree, SOURCE, index_of("x 1")).expect("node");
        assert_eq!(&SOURCE[char_slice(SOURCE, range.start)..char_slice(SOURCE, range.end)], "x");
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
        let start = forward(&tree, SOURCE, 0).expect("forward");
        assert_eq!(
            &SOURCE[..char_slice(SOURCE, start)],
            "(define (f x)\n  (+ x 1))"
        );
    }

    #[test]
    fn backward_from_the_end_lands_on_the_last_token() {
        let tree = tree();
        let end = SOURCE.chars().count();
        // The last named node is the `1` in `(+ x 1)`.
        assert_eq!(backward(&tree, SOURCE, end), Some(21));
    }

    #[test]
    fn forward_at_a_form_end_continues_with_the_next_node() {
        let tree = tree();
        // `(a b) c`: position 5 is the end of the list.
        let moved = forward(&tree, "(a b) c", 5).expect("forward");
        assert_eq!(&"(a b) c"[..moved], "(a b) c");
    }

    #[test]
    fn navigation_terminates_at_the_document_edges() {
        let tree = tree();
        assert_eq!(forward(&tree, SOURCE, SOURCE.chars().count()), None);
        assert_eq!(backward(&tree, SOURCE, 0), None);
    }

    #[test]
    fn kinds_are_reported_without_matching_on_them() {
        let tree = tree();
        assert_eq!(kind_at(&tree, SOURCE, index_of("define")).as_deref(), Some("symbol"));
    }

    fn char_slice(text: &str, char_index: usize) -> usize {
        text.char_indices()
            .nth(char_index)
            .map(|(byte, _)| byte)
            .unwrap_or(text.len())
    }
}
