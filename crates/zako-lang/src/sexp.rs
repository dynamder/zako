//! Scheme sexp operations derived from the tree-sitter tree.
//!
//! These replace the old hand-written scanner: the tree already knows where
//! strings, comments and datum comments are, so every operation here is a
//! query over named nodes instead of a second parser.

use tree_sitter::{Node, Tree};

use crate::tree::{
    byte_of, char_of, deepest_named, forms, is_comment, is_container, top_level_forms,
};

/// Context at a point: enough for indentation, pairing and eval-defun.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParseState {
    /// Number of enclosing lists/vectors.
    pub depth: usize,
    /// Char position of the innermost enclosing open delimiter.
    pub open: Option<usize>,
    /// Point is inside a string (closed or unterminated).
    pub in_string: bool,
    /// Point is inside a line/block/datum comment.
    pub in_comment: bool,
    /// Complete datums after the head of the innermost list.
    pub arg_index: usize,
    /// Char position of the first argument after the head, if any.
    pub first_arg: Option<usize>,
    /// Symbol immediately after the innermost opening delimiter.
    pub head: Option<String>,
    /// The head datum was a list, vector or string rather than an atom.
    pub head_is_list: bool,
}

pub fn parse_state(tree: &Tree, text: &str, char_pos: usize) -> ParseState {
    let root = tree.root_node();
    let byte = byte_of(text, char_pos).min(root.end_byte());
    let Some(node) = deepest_named(root, byte) else {
        return ParseState::default();
    };

    let (in_string, in_comment) = literal_context(node, byte);
    let containers: Vec<Node> = ancestors_from(node)
        .into_iter()
        .filter(|node| is_container(*node) && node.start_byte() <= byte && byte < node.end_byte())
        .collect();

    let mut state = ParseState {
        depth: containers.len(),
        open: containers
            .last()
            .map(|node| char_of(text, node.start_byte())),
        in_string,
        in_comment,
        ..ParseState::default()
    };

    let Some(list) = containers.last() else {
        return state;
    };
    let children = forms(*list);
    let Some(first) = children.first() else {
        return state;
    };
    if first.start_byte() >= byte {
        return state;
    }
    if is_container(*first) || first.kind() == "string" {
        state.head_is_list = true;
    } else {
        state.head = Some(text[first.byte_range()].to_string());
    }
    if let Some(second) = children.get(1) {
        if second.start_byte() < byte {
            state.first_arg = Some(char_of(text, second.start_byte()));
        }
    }
    state.arg_index = children
        .iter()
        .skip(1)
        .filter(|child| child.end_byte() <= byte)
        .count();
    state
}

/// Move over `count` sexps. Negative counts move backward.
pub fn scan_sexps(tree: &Tree, text: &str, from: usize, count: isize) -> Option<usize> {
    let root = tree.root_node();
    let mut byte = byte_of(text, from).min(root.end_byte());
    if count >= 0 {
        for _ in 0..count {
            let node = next_form(root, byte)?;
            byte = node.end_byte();
        }
    } else {
        for _ in 0..(-count) {
            byte = previous_datum_start(root, byte)?;
        }
    }
    Some(char_of(text, byte))
}

/// Matching delimiter for `pos`, or `None`.
pub fn matching_paren(tree: &Tree, text: &str, char_pos: usize) -> Option<usize> {
    let root = tree.root_node();
    let byte = byte_of(text, char_pos).min(root.end_byte());
    let node = deepest_named(root, byte)?;
    let (in_string, in_comment) = literal_context(node, byte);
    if in_string || in_comment {
        return None;
    }
    let rest = text.get(byte..)?;
    let ch = rest.chars().next()?;
    if ch == '(' || ch == '[' || rest.starts_with("#(") {
        return container_starting_at(root, byte).map(|node| char_of(text, node.end_byte() - 1));
    }
    if ch == ')' || ch == ']' {
        return container_ending_at(root, byte + 1).map(|node| char_of(text, node.start_byte()));
    }
    None
}

/// Bounds of the top-level form at `pos`. If `pos` is between forms, the next
/// form is returned; after the last form, the last one is returned.
pub fn defun_bounds(tree: &Tree, text: &str, char_pos: usize) -> Option<(usize, usize)> {
    let mut last = None;
    for form in top_level_forms(tree) {
        let bounds = (
            char_of(text, form.start_byte()),
            char_of(text, form.end_byte()),
        );
        if char_pos <= bounds.1 {
            return Some(bounds);
        }
        last = Some(bounds);
    }
    last
}

/// The datum immediately before `pos` (ignoring trailing whitespace and
/// comments), as a char range.
pub fn sexp_before(tree: &Tree, text: &str, char_pos: usize) -> Option<(usize, usize)> {
    let root = tree.root_node();
    let byte = byte_of(text, char_pos).min(root.end_byte());
    if let Some(node) = deepest_named(root, byte) {
        let inside_leaf = !is_container(node)
            && !is_comment(node)
            && node.id() != root.id()
            && node.start_byte() < byte
            && byte < node.end_byte();
        if inside_leaf {
            let start = prefix_start(node);
            return Some((char_of(text, start), char_of(text, node.end_byte())));
        }
    }
    let mut best = None;
    last_ending_before(root, byte, &mut best);
    best.map(|node| {
        (
            char_of(text, prefix_start(node)),
            char_of(text, node.end_byte()),
        )
    })
}

/// `Err(position)` for the first unbalanced delimiter.
pub fn check_parens(tree: &Tree, text: &str) -> Result<(), usize> {
    let end = parse_state(tree, text, text.chars().count());
    if end.in_string || end.in_comment {
        return Ok(());
    }
    let mut stack: Vec<usize> = Vec::new();
    let mut first_error = None;
    walk_leaves(tree.root_node(), text, &mut stack, &mut first_error);
    if let Some(position) = first_error {
        return Err(position);
    }
    match stack.last() {
        Some(position) => Err(*position),
        None => Ok(()),
    }
}

fn walk_leaves(
    node: Node<'_>,
    text: &str,
    stack: &mut Vec<usize>,
    first_error: &mut Option<usize>,
) {
    if is_comment(node) || node.kind() == "string" {
        return;
    }
    if node.child_count() == 0 {
        let position = char_of(text, node.start_byte());
        match node.kind() {
            "(" | "[" | "#(" | "#u8(" => stack.push(position),
            ")" | "]" if stack.pop().is_none() && first_error.is_none() => {
                *first_error = Some(position);
            }
            ")" | "]" => {}
            _ => {}
        }
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_leaves(child, text, stack, first_error);
    }
}

fn ancestors_from(node: Node<'_>) -> Vec<Node<'_>> {
    let mut ancestors = Vec::new();
    let mut current = Some(node);
    while let Some(node) = current {
        ancestors.push(node);
        current = node.parent();
    }
    ancestors
}

fn literal_context(node: Node<'_>, byte: usize) -> (bool, bool) {
    for ancestor in ancestors_from(node) {
        match ancestor.kind() {
            "string" if ancestor.start_byte() < byte && byte < ancestor.end_byte() => {
                return (true, false);
            }
            "comment" if ancestor.start_byte() < byte && byte <= ancestor.end_byte() => {
                return (false, true);
            }
            "block_comment" | "sexp_comment" | "directive"
                if ancestor.start_byte() < byte && byte < ancestor.end_byte() =>
            {
                return (false, true);
            }
            _ => {}
        }
    }
    for ancestor in ancestors_from(node) {
        if ancestor.is_error() {
            let mut quotes = Vec::new();
            let mut block_opens = Vec::new();
            let mut block_closes = Vec::new();
            collect_error_tokens(ancestor, &mut quotes, &mut block_opens, &mut block_closes);
            if quotes.iter().filter(|start| **start < byte).count() % 2 == 1 {
                return (true, false);
            }
            let opened = block_opens.iter().filter(|start| **start < byte).count();
            let closed = block_closes.iter().filter(|start| **start < byte).count();
            if opened > closed {
                return (false, true);
            }
        }
    }
    (false, false)
}

fn collect_error_tokens(
    node: Node<'_>,
    quotes: &mut Vec<usize>,
    block_opens: &mut Vec<usize>,
    block_closes: &mut Vec<usize>,
) {
    if node.kind() == "string" || node.kind() == "block_comment" || is_comment(node) {
        return;
    }
    if node.child_count() == 0 {
        match node.kind() {
            "\"" => quotes.push(node.start_byte()),
            "#|" => block_opens.push(node.start_byte()),
            "|#" => block_closes.push(node.start_byte()),
            _ => {}
        }
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_error_tokens(child, quotes, block_opens, block_closes);
    }
}

fn next_form(node: Node<'_>, byte: usize) -> Option<Node<'_>> {
    if node.end_byte() <= byte || is_comment(node) {
        return None;
    }
    if node.start_byte() >= byte && node.kind() != "program" {
        return Some(node);
    }
    for child in forms(node) {
        if child.end_byte() <= byte {
            continue;
        }
        if child.start_byte() >= byte {
            return Some(child);
        }
        if let Some(found) = next_form(child, byte) {
            return Some(found);
        }
        return Some(child);
    }
    if node.start_byte() < byte && byte < node.end_byte() {
        return Some(node);
    }
    None
}

fn previous_datum_start(root: Node, byte: usize) -> Option<usize> {
    if byte == 0 {
        return None;
    }
    if let Some(node) = deepest_named(root, byte) {
        let inside_leaf = !is_container(node)
            && !is_comment(node)
            && node.id() != root.id()
            && node.start_byte() < byte
            && byte < node.end_byte();
        if inside_leaf {
            return Some(prefix_start(node));
        }
    }
    let mut best = None;
    last_ending_before(root, byte, &mut best);
    best.map(|node| prefix_start(node))
}

fn last_ending_before<'tree>(node: Node<'tree>, byte: usize, best: &mut Option<Node<'tree>>) {
    if node.start_byte() > byte || is_comment(node) {
        return;
    }
    if node.kind() != "program" && node.end_byte() <= byte {
        let replace = match *best {
            None => true,
            Some(current) => {
                node.end_byte() > current.end_byte()
                    || (node.end_byte() == current.end_byte()
                        && node.start_byte() < current.start_byte())
            }
        };
        if replace {
            *best = Some(node);
        }
    }
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        last_ending_before(child, byte, best);
    }
}

fn container_starting_at<'tree>(node: Node<'tree>, byte: usize) -> Option<Node<'tree>> {
    let mut current = Some(deepest_named(node, byte)?);
    while let Some(node) = current {
        if is_container(node) && node.start_byte() == byte {
            return Some(node);
        }
        current = node.parent();
    }
    None
}

fn container_ending_at<'tree>(node: Node<'tree>, byte: usize) -> Option<Node<'tree>> {
    let mut current = Some(deepest_named(node, byte.saturating_sub(1))?);
    while let Some(node) = current {
        if is_container(node) && node.end_byte() == byte {
            return Some(node);
        }
        current = node.parent();
    }
    None
}

fn prefix_start(node: Node<'_>) -> usize {
    let mut start = node.start_byte();
    let mut current = node;
    while let Some(parent) = current.parent() {
        let prefixed = matches!(
            parent.kind(),
            "quote"
                | "quasiquote"
                | "unquote"
                | "unquote_splicing"
                | "syntax"
                | "quasisyntax"
                | "unsyntax"
                | "unsyntax_splicing"
        );
        if prefixed && parent.end_byte() == node.end_byte() {
            start = parent.start_byte();
            current = parent;
        } else {
            break;
        }
    }
    start
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::Document;
    use crate::scheme::LANGUAGE;

    fn parse_tree(source: &str) -> Tree {
        let mut document = Document::new((LANGUAGE.grammar)());
        document.reparse(source, 1).expect("tree").clone()
    }

    fn at(text: &str, needle: &str) -> usize {
        text[..text.find(needle).unwrap()].chars().count()
    }

    #[test]
    fn parses_head_and_args() {
        let text = "(foo bar\n  baz)";
        let state = parse_state(&parse_tree(text), text, at(text, "baz"));
        assert_eq!(state.depth, 1);
        assert_eq!(state.open, Some(0));
        assert_eq!(state.head.as_deref(), Some("foo"));
        assert_eq!(state.arg_index, 1);
        assert_eq!(state.first_arg, Some(5));
        assert!(!state.in_string);
        assert!(!state.in_comment);
    }

    #[test]
    fn strings_and_comments_do_not_count() {
        let text = "(foo \")\" ; )\n  #| ) |# bar\n  baz)";
        let state = parse_state(&parse_tree(text), text, at(text, "baz"));
        assert_eq!(state.depth, 1);
        assert_eq!(state.head.as_deref(), Some("foo"));
        assert_eq!(state.arg_index, 2);
        assert_eq!(state.first_arg, Some(5));
    }

    #[test]
    fn detects_open_string_and_comment() {
        let text = "(foo \"abc";
        let state = parse_state(&parse_tree(text), text, text.chars().count());
        assert!(state.in_string);
        assert!(!state.in_comment);

        let text = "(foo #| abc";
        let state = parse_state(&parse_tree(text), text, text.chars().count());
        assert!(state.in_comment);

        let text = "(foo ; abc";
        let state = parse_state(&parse_tree(text), text, text.chars().count());
        assert!(state.in_comment);
    }

    #[test]
    fn datum_comments_skip_the_next_form() {
        let text = "(foo #;(bar baz) qux)";
        let state = parse_state(&parse_tree(text), text, text.chars().count() - 1);
        assert_eq!(state.head.as_deref(), Some("foo"));
        assert_eq!(state.arg_index, 1);
        assert_eq!(state.first_arg, Some(at(text, "qux")));
    }

    #[test]
    fn bracket_and_vector_delimiters() {
        let text = "(a [b c]\n d)";
        let state = parse_state(&parse_tree(text), text, text.chars().count() - 1);
        assert_eq!(state.depth, 1);
        assert_eq!(state.arg_index, 2);

        let text = "(a #(1 2)\n b)";
        let state = parse_state(&parse_tree(text), text, text.chars().count() - 1);
        assert_eq!(state.depth, 1);
        assert_eq!(state.arg_index, 2);
    }

    #[test]
    fn scans_forward_and_backward() {
        let text = "(a b) c";
        let tree = parse_tree(text);
        assert_eq!(scan_sexps(&tree, text, 0, 1), Some(5));
        assert_eq!(scan_sexps(&tree, text, 5, 1), Some(7));
        assert_eq!(scan_sexps(&tree, text, 7, -1), Some(6));
        assert_eq!(scan_sexps(&tree, text, 6, -1), Some(0));
        let text = "'foo";
        let tree = parse_tree(text);
        assert_eq!(scan_sexps(&tree, text, 0, 1), Some(4));
        assert_eq!(scan_sexps(&tree, text, 4, -1), Some(0));
    }

    #[test]
    fn scans_past_datum_comments() {
        let text = "(a #; (b) c)";
        let tree = parse_tree(text);
        assert_eq!(scan_sexps(&tree, text, 0, 1), Some(12));
        assert_eq!(scan_sexps(&tree, text, 12, -1), Some(0));
    }

    #[test]
    fn matches_parens_through_strings() {
        let text = "(a \"(\" b)";
        let tree = parse_tree(text);
        assert_eq!(matching_paren(&tree, text, 0), Some(8));
        assert_eq!(matching_paren(&tree, text, 8), Some(0));
        assert_eq!(matching_paren(&tree, text, 3), None);
    }

    #[test]
    fn defun_bounds_around_point() {
        let text = "(define (a) 1)\n\n(define (b)\n  2)\n";
        let tree = parse_tree(text);
        let (start, end) = defun_bounds(&tree, text, at(text, "  2")).unwrap();
        assert_eq!(&text[start..end], "(define (b)\n  2)");
    }

    #[test]
    fn sexp_before_ignores_trailing_comments() {
        let text = "(foo) ; note";
        let tree = parse_tree(text);
        let (start, end) = sexp_before(&tree, text, text.chars().count()).unwrap();
        assert_eq!(&text[start..end], "(foo)");

        let text = "(a b)   ";
        let tree = parse_tree(text);
        let (start, end) = sexp_before(&tree, text, text.chars().count()).unwrap();
        assert_eq!(&text[start..end], "(a b)");
    }

    #[test]
    fn check_parens_reports_imbalance() {
        let text = "(a (b) c)";
        assert!(check_parens(&parse_tree(text), text).is_ok());
        let text = "(a (b)";
        assert!(check_parens(&parse_tree(text), text).is_err());
        let text = "(a))";
        assert_eq!(check_parens(&parse_tree(text), text), Err(3));
        let text = "\"()\"";
        assert!(check_parens(&parse_tree(text), text).is_ok());
        let text = "#; (dead) (live)";
        assert!(check_parens(&parse_tree(text), text).is_ok());
    }
}
