//! Scheme sexp operations derived from the tree-sitter tree.
//!
//! These replace the old hand-written scanner: the tree already knows where
//! strings, comments and datum comments are, so every operation here is a
//! query over named nodes instead of a second parser.

use tree_sitter::{Node, Tree};
use zako_core::pos::{BytePos, CharPos};

use crate::tree::{
    CharIndex, byte_of, char_of, deepest_named, forms, is_comment, is_container, top_level_forms,
};

/// Context at a point: enough for indentation, pairing and eval-defun.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ParseState {
    /// Number of enclosing lists/vectors.
    pub depth: usize,
    /// Char position of the innermost enclosing open delimiter.
    pub open: Option<CharPos>,
    /// Point is inside a string (closed or unterminated).
    pub in_string: bool,
    /// Point is inside a line/block/datum comment.
    pub in_comment: bool,
    /// Point is inside a block comment that never closes.
    pub unterminated_comment: bool,
    /// Complete datums after the head of the innermost list.
    pub arg_index: usize,
    /// Char position of the first argument after the head, if any.
    pub first_arg: Option<CharPos>,
    /// Symbol immediately after the innermost opening delimiter.
    pub head: Option<String>,
    /// The head datum was a list, vector or string rather than an atom.
    pub head_is_list: bool,
}

pub fn parse_state(tree: &Tree, text: &str, char_pos: CharPos) -> ParseState {
    let root = tree.root_node();
    let byte = byte_of(text, char_pos).min(BytePos::new(root.end_byte()));
    let Some(node) = deepest_named(root, byte) else {
        return ParseState::default();
    };

    let (in_string, in_comment, unterminated_comment) = literal_context(text, node, byte);
    let containers: Vec<Node> = ancestors_from(node)
        .into_iter()
        .filter(|node| {
            is_container(*node) && node.start_byte() <= byte.get() && byte.get() < node.end_byte()
        })
        .collect();

    let mut state = ParseState {
        depth: containers.len(),
        open: containers
            .last()
            .map(|node| char_of(text, BytePos::new(node.start_byte()))),
        in_string,
        in_comment,
        unterminated_comment,
        ..ParseState::default()
    };

    let Some(list) = containers.last() else {
        return state;
    };
    let children = forms(*list);
    let Some(first) = children.first() else {
        return state;
    };
    if first.start_byte() >= byte.get() {
        return state;
    }
    if is_container(*first) || first.kind() == "string" {
        state.head_is_list = true;
    } else {
        state.head = Some(text[first.byte_range()].to_string());
    }
    if let Some(second) = children.get(1)
        && second.start_byte() < byte.get()
    {
        state.first_arg = Some(char_of(text, BytePos::new(second.start_byte())));
    }
    state.arg_index = children
        .iter()
        .skip(1)
        .filter(|child| child.end_byte() <= byte.get())
        .count();
    state
}

/// Move over `count` sexps. Negative counts move backward.
pub fn scan_sexps(tree: &Tree, text: &str, from: CharPos, count: isize) -> Option<CharPos> {
    let root = tree.root_node();
    let mut byte = byte_of(text, from).min(BytePos::new(root.end_byte()));
    if count >= 0 {
        for _ in 0..count {
            let node = next_form(root, byte)?;
            byte = BytePos::new(node.end_byte());
        }
    } else {
        for _ in 0..(-count) {
            byte = previous_datum_start(root, byte)?;
        }
    }
    Some(char_of(text, byte))
}

/// Start of the next form at or after `from`, skipping whitespace and comments.
pub fn form_start(tree: &Tree, text: &str, from: CharPos) -> Option<CharPos> {
    let root = tree.root_node();
    let byte = byte_of(text, from).min(BytePos::new(root.end_byte()));
    next_form(root, byte).map(|node| char_of(text, BytePos::new(node.start_byte())))
}

/// Whether a standalone Scheme text ends with an unfinished form, string or
/// block comment.
pub fn text_incomplete(text: &str) -> bool {
    let profile = crate::scheme::profile();
    let Ok(mut document) = crate::parse::Document::new(profile.grammar.language(), profile.id)
    else {
        return true;
    };
    let Ok(tree) = document.reparse(text, 1).cloned() else {
        return true;
    };
    if tree.root_node().has_error() {
        return true;
    }
    let end = CharPos::new(text.chars().count());
    let state = parse_state(&tree, text, end);
    state.depth > 0 || state.in_string || state.unterminated_comment
}

/// Matching delimiter for `pos`, or `None`.
pub fn matching_paren(tree: &Tree, text: &str, char_pos: CharPos) -> Option<CharPos> {
    let root = tree.root_node();
    let byte = byte_of(text, char_pos).min(BytePos::new(root.end_byte()));
    let node = deepest_named(root, byte)?;
    let (in_string, in_comment, _) = literal_context(text, node, byte);
    if in_string || in_comment {
        return None;
    }
    let rest = text.get(byte.get()..)?;
    let ch = rest.chars().next()?;
    if ch == '(' || ch == '[' || rest.starts_with("#(") {
        return container_starting_at(root, byte)
            .map(|node| char_of(text, BytePos::new(node.end_byte() - 1)));
    }
    if ch == ')' || ch == ']' {
        return container_ending_at(root, byte + 1)
            .map(|node| char_of(text, BytePos::new(node.start_byte())));
    }
    None
}

/// Bounds of the top-level form at `pos`. If `pos` is between forms, the next
/// form is returned; after the last form, the last one is returned.
pub fn defun_bounds(tree: &Tree, text: &str, char_pos: CharPos) -> Option<(CharPos, CharPos)> {
    let index = CharIndex::new(text);
    let byte = index.byte_of(char_pos);
    let mut last = None;
    for form in top_level_forms(tree) {
        let bounds = (
            BytePos::new(form.start_byte()),
            BytePos::new(form.end_byte()),
        );
        if byte <= bounds.1 {
            return Some((index.char_of(bounds.0.get()), index.char_of(bounds.1.get())));
        }
        last = Some(bounds);
    }
    last.map(|(start, end)| (index.char_of(start.get()), index.char_of(end.get())))
}

/// The datum immediately before `pos` (ignoring trailing whitespace and
/// comments), as a char range.
pub fn sexp_before(tree: &Tree, text: &str, char_pos: CharPos) -> Option<(CharPos, CharPos)> {
    let root = tree.root_node();
    let byte = byte_of(text, char_pos).min(BytePos::new(root.end_byte()));
    if let Some(node) = deepest_named(root, byte) {
        let inside_leaf = !is_container(node)
            && !is_comment(node)
            && node.id() != root.id()
            && node.start_byte() < byte.get()
            && byte.get() < node.end_byte();
        if inside_leaf {
            return Some((
                char_of(text, prefix_start(node)),
                char_of(text, BytePos::new(node.end_byte())),
            ));
        }
    }
    let mut best = None;
    last_ending_before(root, byte, &mut best);
    best.map(|node| {
        (
            char_of(text, prefix_start(node)),
            char_of(text, BytePos::new(node.end_byte())),
        )
    })
}

/// `Err(position)` for the first unbalanced delimiter.
pub fn check_parens(tree: &Tree, text: &str) -> Result<(), CharPos> {
    let end = parse_state(tree, text, CharPos::new(text.chars().count()));
    if end.in_string || end.in_comment {
        return Ok(());
    }
    let mut stack: Vec<BytePos> = Vec::new();
    let mut first_error = None;
    walk_leaves(tree.root_node(), &mut stack, &mut first_error);
    match first_error.or(stack.last().copied()) {
        Some(byte) => Err(char_of(text, byte)),
        None => Ok(()),
    }
}

fn walk_leaves(node: Node<'_>, stack: &mut Vec<BytePos>, first_error: &mut Option<BytePos>) {
    if is_comment(node) || node.kind() == "string" {
        return;
    }
    if node.child_count() == 0 {
        let position = BytePos::new(node.start_byte());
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
        walk_leaves(child, stack, first_error);
    }
}

/// Collect `ERROR` and `MISSING` nodes as diagnostics.
///
/// Anonymous missing nodes are only reachable through `is_missing`, so both
/// kinds are checked. A whole tree is walked, so positions come from one
/// `CharIndex` instead of a scan per diagnostic.
pub fn syntax_errors(tree: &Tree, text: &str) -> Vec<zako_core::Diagnostic> {
    let index = CharIndex::new(text);
    let mut diagnostics = Vec::new();
    collect_errors(tree.root_node(), &index, &mut diagnostics);
    diagnostics
}

fn collect_errors(
    node: Node<'_>,
    index: &CharIndex<'_>,
    diagnostics: &mut Vec<zako_core::Diagnostic>,
) {
    if node.is_error() || node.is_missing() {
        let start = index.char_of(node.start_byte());
        let end = index
            .char_of(node.end_byte())
            .max(CharPos::new(start.get() + 1));
        diagnostics.push(zako_core::Diagnostic {
            start: zako_core::pos::SourcePos::new(start.get()),
            end: zako_core::pos::SourcePos::new(end.get()),
            severity: 1,
            message: if node.is_missing() {
                format!("missing `{}`", node.kind())
            } else {
                "syntax error".to_string()
            },
            source: Some("tree-sitter".to_string()),
            code: None,
        });
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_errors(child, index, diagnostics);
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

fn literal_context(text: &str, node: Node<'_>, byte: BytePos) -> (bool, bool, bool) {
    for ancestor in ancestors_from(node) {
        match ancestor.kind() {
            "string" if ancestor.start_byte() < byte.get() && byte.get() < ancestor.end_byte() => {
                return (true, false, false);
            }
            "comment"
                if ancestor.start_byte() < byte.get() && byte.get() <= ancestor.end_byte() =>
            {
                return (false, true, false);
            }
            "block_comment"
                if ancestor.start_byte() < byte.get() && byte.get() <= ancestor.end_byte() =>
            {
                let closed = block_comment_closed(ancestor, text);
                if byte.get() < ancestor.end_byte() || !closed {
                    return (false, true, !closed);
                }
            }
            "sexp_comment" | "directive"
                if ancestor.start_byte() < byte.get() && byte.get() < ancestor.end_byte() =>
            {
                return (false, true, false);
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
                return (true, false, false);
            }
            let opened = block_opens.iter().filter(|start| **start < byte).count();
            let closed = block_closes.iter().filter(|start| **start < byte).count();
            if opened > closed {
                return (false, true, true);
            }
        }
    }
    (false, false, false)
}

fn block_comment_closed(node: Node<'_>, text: &str) -> bool {
    let Some(fragment) = text.get(node.byte_range()) else {
        return false;
    };
    let bytes = fragment.as_bytes();
    let mut depth: usize = 0;
    let mut index = 0;
    while index + 1 < bytes.len() {
        match &bytes[index..index + 2] {
            b"#|" => {
                depth += 1;
                index += 2;
            }
            b"|#" => {
                depth = depth.saturating_sub(1);
                index += 2;
            }
            _ => index += 1,
        }
    }
    depth == 0
}

fn collect_error_tokens(
    node: Node<'_>,
    quotes: &mut Vec<BytePos>,
    block_opens: &mut Vec<BytePos>,
    block_closes: &mut Vec<BytePos>,
) {
    if node.kind() == "string" || node.kind() == "block_comment" || is_comment(node) {
        return;
    }
    if node.child_count() == 0 {
        match node.kind() {
            "\"" => quotes.push(BytePos::new(node.start_byte())),
            "#|" => block_opens.push(BytePos::new(node.start_byte())),
            "|#" => block_closes.push(BytePos::new(node.start_byte())),
            _ => {}
        }
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_error_tokens(child, quotes, block_opens, block_closes);
    }
}

fn next_form(node: Node<'_>, byte: BytePos) -> Option<Node<'_>> {
    if node.end_byte() <= byte.get() || is_comment(node) {
        return None;
    }
    if node.start_byte() >= byte.get() && node.kind() != "program" {
        return Some(node);
    }
    for child in forms(node) {
        if child.end_byte() <= byte.get() {
            continue;
        }
        if child.start_byte() >= byte.get() {
            return Some(child);
        }
        if let Some(found) = next_form(child, byte) {
            return Some(found);
        }
        return Some(child);
    }
    if node.kind() != "program" && node.start_byte() < byte.get() && byte.get() < node.end_byte() {
        return Some(node);
    }
    None
}

fn previous_datum_start(root: Node, byte: BytePos) -> Option<BytePos> {
    if byte == BytePos::ZERO {
        return None;
    }
    if let Some(node) = deepest_named(root, byte) {
        let inside_leaf = !is_container(node)
            && !is_comment(node)
            && node.id() != root.id()
            && node.start_byte() < byte.get()
            && byte.get() < node.end_byte();
        if inside_leaf {
            return Some(prefix_start(node));
        }
    }
    let mut best = None;
    last_ending_before(root, byte, &mut best);
    best.map(prefix_start)
}

fn last_ending_before<'tree>(node: Node<'tree>, byte: BytePos, best: &mut Option<Node<'tree>>) {
    if node.start_byte() > byte.get() || is_comment(node) {
        return;
    }
    if node.kind() != "program" && node.end_byte() <= byte.get() {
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

fn container_starting_at<'tree>(node: Node<'tree>, byte: BytePos) -> Option<Node<'tree>> {
    let mut current = Some(deepest_named(node, byte)?);
    while let Some(node) = current {
        if is_container(node) && node.start_byte() == byte.get() {
            return Some(node);
        }
        current = node.parent();
    }
    None
}

fn container_ending_at<'tree>(node: Node<'tree>, byte: BytePos) -> Option<Node<'tree>> {
    let mut current = Some(deepest_named(node, byte.saturating_sub(1))?);
    while let Some(node) = current {
        if is_container(node) && node.end_byte() == byte.get() {
            return Some(node);
        }
        current = node.parent();
    }
    None
}

fn prefix_start(node: Node<'_>) -> BytePos {
    let mut start = BytePos::new(node.start_byte());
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
            start = BytePos::new(parent.start_byte());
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

    fn parse_tree(source: &str) -> Tree {
        let profile = crate::scheme::profile();
        let mut document = Document::new(profile.grammar.language(), profile.id).expect("document");
        document.reparse(source, 1).expect("tree").clone()
    }

    fn at(text: &str, needle: &str) -> CharPos {
        CharPos::new(text[..text.find(needle).unwrap()].chars().count())
    }

    #[test]
    fn parses_head_and_args() {
        let text = "(foo bar\n  baz)";
        let state = parse_state(&parse_tree(text), text, at(text, "baz"));
        assert_eq!(state.depth, 1);
        assert_eq!(state.open, Some(CharPos::new(0)));
        assert_eq!(state.head.as_deref(), Some("foo"));
        assert_eq!(state.arg_index, 1);
        assert_eq!(state.first_arg, Some(CharPos::new(5)));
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
        assert_eq!(state.first_arg, Some(CharPos::new(5)));
    }

    #[test]
    fn detects_open_string_and_comment() {
        let text = "(foo \"abc";
        let state = parse_state(&parse_tree(text), text, CharPos::new(text.chars().count()));
        assert!(state.in_string);
        assert!(!state.in_comment);

        let text = "(foo #| abc";
        let state = parse_state(&parse_tree(text), text, CharPos::new(text.chars().count()));
        assert!(state.in_comment);

        let text = "(foo ; abc";
        let state = parse_state(&parse_tree(text), text, CharPos::new(text.chars().count()));
        assert!(state.in_comment);
        assert!(!state.unterminated_comment);
    }

    #[test]
    fn detects_unterminated_block_comment_at_eof() {
        let text = "#| unfinished";
        let state = parse_state(&parse_tree(text), text, CharPos::new(text.chars().count()));
        assert!(state.in_comment);
        assert!(state.unterminated_comment);

        let text = "#| closed |#";
        let state = parse_state(&parse_tree(text), text, CharPos::new(text.chars().count()));
        assert!(!state.in_comment);
        assert!(!state.unterminated_comment);
    }

    #[test]
    fn datum_comments_skip_the_next_form() {
        let text = "(foo #;(bar baz) qux)";
        let state = parse_state(
            &parse_tree(text),
            text,
            CharPos::new(text.chars().count() - 1),
        );
        assert_eq!(state.head.as_deref(), Some("foo"));
        assert_eq!(state.arg_index, 1);
        assert_eq!(state.first_arg, Some(at(text, "qux")));
    }

    #[test]
    fn bracket_and_vector_delimiters() {
        let text = "(a [b c]\n d)";
        let state = parse_state(
            &parse_tree(text),
            text,
            CharPos::new(text.chars().count() - 1),
        );
        assert_eq!(state.depth, 1);
        assert_eq!(state.arg_index, 2);

        let text = "(a #(1 2)\n b)";
        let state = parse_state(
            &parse_tree(text),
            text,
            CharPos::new(text.chars().count() - 1),
        );
        assert_eq!(state.depth, 1);
        assert_eq!(state.arg_index, 2);
    }

    #[test]
    fn scans_forward_and_backward() {
        let text = "(a b) c";
        let tree = parse_tree(text);
        assert_eq!(
            scan_sexps(&tree, text, CharPos::new(0), 1),
            Some(CharPos::new(5))
        );
        assert_eq!(
            scan_sexps(&tree, text, CharPos::new(5), 1),
            Some(CharPos::new(7))
        );
        assert_eq!(
            scan_sexps(&tree, text, CharPos::new(7), -1),
            Some(CharPos::new(6))
        );
        assert_eq!(
            scan_sexps(&tree, text, CharPos::new(6), -1),
            Some(CharPos::new(0))
        );
        let text = "'foo";
        let tree = parse_tree(text);
        assert_eq!(
            scan_sexps(&tree, text, CharPos::new(0), 1),
            Some(CharPos::new(4))
        );
        assert_eq!(
            scan_sexps(&tree, text, CharPos::new(4), -1),
            Some(CharPos::new(0))
        );
    }

    #[test]
    fn scans_past_datum_comments() {
        let text = "(a #; (b) c)";
        let tree = parse_tree(text);
        assert_eq!(
            scan_sexps(&tree, text, CharPos::new(0), 1),
            Some(CharPos::new(12))
        );
        assert_eq!(
            scan_sexps(&tree, text, CharPos::new(12), -1),
            Some(CharPos::new(0))
        );
    }

    #[test]
    fn matches_parens_through_strings() {
        let text = "(a \"(\" b)";
        let tree = parse_tree(text);
        assert_eq!(
            matching_paren(&tree, text, CharPos::new(0)),
            Some(CharPos::new(8))
        );
        assert_eq!(
            matching_paren(&tree, text, CharPos::new(8)),
            Some(CharPos::new(0))
        );
        assert_eq!(matching_paren(&tree, text, CharPos::new(3)), None);
    }

    #[test]
    fn defun_bounds_around_point() {
        let text = "(define (a) 1)\n\n(define (b)\n  2)\n";
        let tree = parse_tree(text);
        let (start, end) = defun_bounds(&tree, text, at(text, "  2")).unwrap();
        assert_eq!(&text[start.get()..end.get()], "(define (b)\n  2)");
    }

    #[test]
    fn sexp_before_ignores_trailing_comments() {
        let text = "(foo) ; note";
        let tree = parse_tree(text);
        let (start, end) = sexp_before(&tree, text, CharPos::new(text.chars().count())).unwrap();
        assert_eq!(&text[start.get()..end.get()], "(foo)");

        let text = "(a b)   ";
        let tree = parse_tree(text);
        let (start, end) = sexp_before(&tree, text, CharPos::new(text.chars().count())).unwrap();
        assert_eq!(&text[start.get()..end.get()], "(a b)");
    }

    #[test]
    fn check_parens_reports_imbalance() {
        let text = "(a (b) c)";
        assert!(check_parens(&parse_tree(text), text).is_ok());
        let text = "(a (b)";
        assert!(check_parens(&parse_tree(text), text).is_err());
        let text = "(a))";
        assert_eq!(check_parens(&parse_tree(text), text), Err(CharPos::new(3)));
        let text = "\"()\"";
        assert!(check_parens(&parse_tree(text), text).is_ok());
        let text = "#; (dead) (live)";
        assert!(check_parens(&parse_tree(text), text).is_ok());
    }

    #[test]
    fn datum_comment_with_block_text_is_complete_at_eof() {
        let text = "#;(foo \"#|\")";
        let tree = parse_tree(text);
        let end = CharPos::new(text.chars().count());
        let state = parse_state(&tree, text, end);
        assert!(!state.in_comment);
        assert!(!state.unterminated_comment);

        let state = parse_state(&tree, text, at(text, "foo"));
        assert!(state.in_comment);
        assert!(!state.unterminated_comment);
    }

    #[test]
    fn directive_is_complete_at_eof() {
        let text = "#!fold-case";
        let tree = parse_tree(text);
        let end = CharPos::new(text.chars().count());
        let state = parse_state(&tree, text, end);
        assert!(!state.in_comment);
        assert!(!state.unterminated_comment);
    }

    #[test]
    fn scan_sexps_stops_before_trailing_comment() {
        let text = "(define a 1)\n#;(foo \"#|\")";
        let tree = parse_tree(text);
        let first_end = CharPos::new(text.find('\n').unwrap());
        assert_eq!(scan_sexps(&tree, text, CharPos::new(0), 1), Some(first_end));
        assert_eq!(scan_sexps(&tree, text, first_end, 1), None);
    }

    #[test]
    fn form_start_skips_whitespace_and_comments() {
        let text = ";; lead\n#| block |#\n  #;(dead) (a b)";
        let tree = parse_tree(text);
        assert_eq!(
            form_start(&tree, text, CharPos::new(0)),
            Some(at(text, "(a b)"))
        );
        assert_eq!(
            form_start(&tree, text, CharPos::new(text.chars().count())),
            None
        );
    }

    #[test]
    fn text_incomplete_requires_unfinished_syntax() {
        assert!(text_incomplete("#| unfinished"));
        assert!(!text_incomplete("#| closed |#"));
        assert!(!text_incomplete(";; note\n"));
        assert!(text_incomplete("(define x"));
        assert!(text_incomplete("\"abc"));
        assert!(text_incomplete("#;"));
        assert!(!text_incomplete("#;(foo \"#|\")"));
    }
}
