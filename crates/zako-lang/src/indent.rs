//! Language-agnostic indentation context derived from the syntax tree.
//!
//! Nothing here knows about Scheme forms. The context describes the enclosing
//! branch node in generic terms (its start column, its first two children, how
//! many children are complete before the point); the *mode* decides what that
//! means via its own rules table.

use tree_sitter::{Node, Tree};
use zako_core::grapheme::display_width_with_tabs;
use zako_core::pos::{BytePos, CharPos};

use crate::tree::{byte_of, deepest_named};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndentContext {
    /// Display column (tabs expanded) where the enclosing branch node starts
    /// in the parsed source text (`(` for a list). Virtual display text is not
    /// part of the parse. `None` at the top level or when there is no
    /// enclosing branch.
    pub open_column: Option<usize>,
    /// Display column of the second child, but only when it starts on the same
    /// line as the branch. `None` means "the first argument is elsewhere".
    pub first_arg_column: Option<usize>,
    /// Text of the first child when that child is a single token.
    pub head: String,
    /// The first child has children of its own (a nested form).
    pub head_is_branch: bool,
    /// Children after the first that end before the point.
    pub completed_after_head: usize,
    /// The point sits inside a token (string, comment, ...) spanning lines, so
    /// the line must not be re-indented.
    pub in_multiline_token: bool,
}

/// Compute the indent context for the line starting at `char_pos`.
pub fn context(tree: &Tree, text: &str, char_pos: CharPos, tab_width: usize) -> IndentContext {
    context_with_column_offset(tree, text, char_pos, tab_width, 0)
}

/// Compute the indent context when `text` is a window whose first line starts
/// at display column `column_offset` in the source.
pub fn context_with_column_offset(
    tree: &Tree,
    text: &str,
    char_pos: CharPos,
    tab_width: usize,
    column_offset: usize,
) -> IndentContext {
    let byte = byte_of(text, char_pos);
    let root = tree.root_node();
    if byte.get() > root.end_byte() {
        return IndentContext::default();
    }

    let inside = deepest_named(root, byte);
    let Some(node) = inside else {
        return IndentContext::default();
    };

    let in_multiline_token = node.start_byte() < byte.get()
        && byte.get() < node.end_byte()
        && node.named_child_count() == 0
        && text[node.byte_range()].contains('\n');

    // A point exactly at the start of a branch node is *before* that node's
    // content, so the enclosing branch is its parent. This is what makes the
    // first line of a form indent relative to the form above it, not to itself.
    let anchor = if node.start_byte() == byte.get() && node.named_child_count() > 0 {
        node.parent()
    } else {
        Some(node)
    };
    let Some(branch) = anchor.and_then(nearest_branch) else {
        return IndentContext {
            in_multiline_token,
            ..IndentContext::default()
        };
    };

    // The root is "top level", not a container.
    if branch.id() == root.id() {
        return IndentContext {
            in_multiline_token,
            ..IndentContext::default()
        };
    }

    let open_column = Some(column_of(
        text,
        BytePos::new(branch.start_byte()),
        tab_width,
        column_offset,
    ));

    let mut first_arg_column = None;
    if let Some(first) = named_child(branch, 1) {
        let branch_line_end = line_end_byte(text, BytePos::new(branch.start_byte()));
        if first.start_byte() <= branch_line_end.get() {
            first_arg_column = Some(column_of(
                text,
                BytePos::new(first.start_byte()),
                tab_width,
                column_offset,
            ));
        }
    }

    let mut head = String::new();
    let mut head_is_branch = false;
    if let Some(first) = named_child(branch, 0) {
        if first.named_child_count() == 0 {
            head = text[first.byte_range()].to_string();
        } else {
            head_is_branch = true;
        }
    }

    let mut completed_children: usize = 0;
    let mut cursor = branch.walk();
    for child in branch.named_children(&mut cursor) {
        if child.end_byte() <= byte.get() {
            completed_children += 1;
        }
    }
    let has_head = branch.named_child_count() > 0;
    let completed_after_head = completed_children.saturating_sub(usize::from(has_head));

    IndentContext {
        open_column,
        first_arg_column,
        head,
        head_is_branch,
        completed_after_head,
        in_multiline_token,
    }
}

fn nearest_branch(node: Node) -> Option<Node> {
    let mut current = Some(node);
    while let Some(node) = current {
        if node.named_child_count() > 0 {
            return Some(node);
        }
        current = node.parent();
    }
    None
}

fn named_child(node: Node, index: usize) -> Option<Node> {
    let mut cursor = node.walk();
    let children: Vec<Node> = node.named_children(&mut cursor).collect();
    children.get(index).copied()
}

/// Display column of `byte` on its line.
fn column_of(text: &str, byte: BytePos, tab_width: usize, column_offset: usize) -> usize {
    let byte = byte.get();
    let newline = text[..byte].rfind('\n');
    let start = newline.map(|index| index + 1).unwrap_or(0);
    let width = display_width_with_tabs(&text[start..byte], tab_width);
    if newline.is_none() {
        width + column_offset
    } else {
        width
    }
}

fn line_end_byte(text: &str, byte: BytePos) -> BytePos {
    let byte = byte.get();
    BytePos::new(
        text[byte..]
            .find('\n')
            .map(|offset| byte + offset)
            .unwrap_or(text.len()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::Document;

    fn context_of(text: &str, needle_char: CharPos) -> IndentContext {
        let profile = crate::scheme::profile();
        let mut document = Document::new(profile.grammar.language(), profile.id).expect("document");
        let tree = document.reparse(text, 1).expect("tree");
        context(tree, text, needle_char, 8)
    }

    /// Char index of the start of the line containing `needle`.
    fn line_start_of(text: &str, needle: &str) -> CharPos {
        let byte = text.find(needle).expect("needle");
        let line_start = text[..byte].rfind('\n').map(|i| i + 1).unwrap_or(0);
        CharPos::new(text[..line_start].chars().count())
    }

    #[test]
    fn top_level_has_no_container() {
        let text = "(define x 1)\n";
        let context = context_of(text, CharPos::ZERO);
        assert_eq!(context.open_column, None);
    }

    #[test]
    fn body_lines_see_the_enclosing_branch_and_head() {
        let text = "(define (f x)\n  (+ x 1))\n";
        let context = context_of(text, line_start_of(text, "(+ x 1)"));
        assert_eq!(context.open_column, Some(0));
        assert_eq!(context.head, "define");
        assert!(!context.head_is_branch);
        assert_eq!(context.completed_after_head, 1);
        assert_eq!(context.first_arg_column, Some(8));
    }

    #[test]
    fn first_argument_column_is_none_when_it_is_on_another_line() {
        let text = "(define\n  (f x)\n  body)\n";
        let context = context_of(text, line_start_of(text, "body)"));
        assert_eq!(context.open_column, Some(0));
        assert_eq!(context.first_arg_column, None);
        assert_eq!(context.head, "define");
        assert_eq!(context.completed_after_head, 1);
    }

    #[test]
    fn nested_head_is_reported_as_branch() {
        let text = "((f x)\n  y)\n";
        let context = context_of(text, line_start_of(text, "y)"));
        assert!(context.head_is_branch);
        assert_eq!(context.head, "");
    }

    #[test]
    fn point_inside_a_multiline_token_is_flagged() {
        let text = "(display \"one\n  two\")\n";
        let context = context_of(text, line_start_of(text, "two\""));
        assert!(context.in_multiline_token);
    }

    #[test]
    fn tab_indentation_is_measured_in_display_columns() {
        let text = "\t(define x\n\t  1)\n";
        let context = context_of(text, line_start_of(text, "1)"));
        assert_eq!(context.open_column, Some(8));
    }
}
