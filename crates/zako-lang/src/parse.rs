//! One parser per buffer, reusing the previous tree so edits stay incremental.
//!
//! The caller owns locking: a `Document` never touches the editor, it only
//! receives text snapshots. A document remembers the language it was created
//! for so a buffer that switches languages gets a fresh parser and tree, and the
//! source range its text covers so a windowed tree reports positions relative
//! to that window.

use tree_sitter::{InputEdit, Parser, Point, Tree};
use zako_core::pos::{BytePos, CharPos, CharRange};

use crate::profile::LanguageError;

pub struct Document {
    language_id: String,
    parser: Parser,
    tree: Option<Tree>,
    /// Buffer version the cached tree corresponds to.
    version: u64,
    /// Source range the cached tree was parsed from; positions inside the tree
    /// are relative to `window.start`.
    window: CharRange,
    /// Text the cached tree was parsed from, needed to describe the next edit.
    text: String,
}

impl Document {
    pub fn new(
        language: tree_sitter::Language,
        language_id: impl Into<String>,
    ) -> Result<Self, LanguageError> {
        let mut parser = Parser::new();
        parser
            .set_language(&language)
            .map_err(|error| LanguageError::new(format!("grammar ABI mismatch: {error}")))?;
        Ok(Self {
            language_id: language_id.into(),
            parser,
            tree: None,
            version: u64::MAX,
            window: CharRange::default(),
            text: String::new(),
        })
    }

    pub fn language_id(&self) -> &str {
        &self.language_id
    }

    pub fn tree(&self) -> Option<&Tree> {
        self.tree.as_ref()
    }

    /// Source range the tree describes. Tree positions are relative to its
    /// start.
    pub fn window(&self) -> CharRange {
        self.window
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Reparse the whole of `text`.
    pub fn reparse(&mut self, text: &str, version: u64) -> Result<&Tree, LanguageError> {
        let window = CharRange::new(CharPos::ZERO, CharPos::new(text.chars().count()));
        self.reparse_window(text, window, version)
    }

    /// Reparse `text`, the source slice covered by `window`.
    ///
    /// The edit between the previous and current text is computed here (longest
    /// common prefix/suffix) and applied with `Tree::edit`, so tree-sitter only
    /// re-parses the changed region. Feeding an *unedited* old tree is wrong:
    /// parsing `""` after `"(define x 1)"` then yields a root spanning the old
    /// text, which panics inside query predicates that slice the new text.
    pub fn reparse_window(
        &mut self,
        text: &str,
        window: CharRange,
        version: u64,
    ) -> Result<&Tree, LanguageError> {
        if self.tree.is_some() && self.version == version && self.window == window {
            return self
                .tree
                .as_ref()
                .ok_or_else(|| LanguageError::new("cached tree disappeared"));
        }

        let Document {
            parser,
            tree,
            version: _,
            window: _,
            text: previous,
            language_id: _,
        } = self;

        if let Some(old) = tree.as_mut()
            && let Some((start, old_end, new_end)) = diff_edit(previous, text)
        {
            old.edit(&InputEdit {
                start_byte: start,
                old_end_byte: old_end,
                new_end_byte: new_end,
                start_position: point_at(previous, start),
                old_end_position: point_at(previous, old_end),
                new_end_position: point_at(text, new_end),
            });
        }

        let parsed = parser.parse(text, tree.as_ref());
        // Safety net: a tree whose root reaches past the text would make query
        // predicates index out of bounds. Fall back to a cold parse.
        *tree = match parsed {
            Some(tree) if tree.root_node().end_byte() <= text.len() => Some(tree),
            _ => parser.parse(text, None),
        };
        let Some(tree) = tree.as_ref() else {
            return Err(LanguageError::new("tree-sitter returned no tree"));
        };
        previous.clear();
        previous.push_str(text);
        self.version = version;
        self.window = window;
        Ok(tree)
    }
}

/// The text a tree was parsed from, plus its offset in the source.
///
/// Tree positions are relative to [`TreeSource::text`]; consumers convert at
/// their own boundary with [`TreeSource::to_local`] / [`TreeSource::to_source`].
pub struct TreeSource<'a> {
    text: &'a str,
    base: CharPos,
    column_offset: usize,
}

impl<'a> TreeSource<'a> {
    pub fn new(text: &'a str, base: CharPos) -> Self {
        Self {
            text,
            base,
            column_offset: 0,
        }
    }

    pub fn with_column_offset(mut self, column_offset: usize) -> Self {
        self.column_offset = column_offset;
        self
    }

    pub fn text(&self) -> &'a str {
        self.text
    }

    pub fn base(&self) -> CharPos {
        self.base
    }

    /// Display column of the window's first character on its source line.
    pub fn column_offset(&self) -> usize {
        self.column_offset
    }

    pub fn to_local(&self, pos: CharPos) -> CharPos {
        CharPos::new(pos.get().saturating_sub(self.base.get()))
    }

    pub fn to_source(&self, local: CharPos) -> CharPos {
        CharPos::new(self.base.get().saturating_add(local.get()))
    }

    pub fn byte_of(&self, pos: CharPos) -> BytePos {
        crate::tree::byte_of(self.text, self.to_local(pos))
    }

    pub fn char_of(&self, byte: BytePos) -> CharPos {
        self.to_source(crate::tree::char_of(self.text, byte))
    }
}

/// `(start, old_end, new_end)` in bytes for the changed middle of the text,
/// aligned to char boundaries.
fn diff_edit(previous: &str, current: &str) -> Option<(usize, usize, usize)> {
    if previous == current {
        return None;
    }
    let old = previous.as_bytes();
    let new = current.as_bytes();

    let mut prefix = 0;
    let limit = old.len().min(new.len());
    while prefix < limit && old[prefix] == new[prefix] {
        prefix += 1;
    }
    while prefix > 0 && !current.is_char_boundary(prefix) {
        prefix -= 1;
    }

    let mut suffix = 0;
    while suffix < old.len() - prefix
        && suffix < new.len() - prefix
        && old[old.len() - 1 - suffix] == new[new.len() - 1 - suffix]
    {
        suffix += 1;
    }
    while suffix > 0 && !current.is_char_boundary(new.len() - suffix) {
        suffix -= 1;
    }

    Some((prefix, old.len() - suffix, new.len() - suffix))
}

/// Byte offset → tree-sitter `Point` (row, byte column).
fn point_at(text: &str, byte: usize) -> Point {
    let clamped = byte.min(text.len());
    let row = text[..clamped].matches('\n').count();
    let column = clamped
        - text[..clamped]
            .rfind('\n')
            .map(|index| index + 1)
            .unwrap_or(0);
    Point::new(row, column)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn document() -> Document {
        let profile = crate::scheme::profile();
        Document::new(profile.grammar.language(), profile.id).unwrap()
    }

    #[test]
    fn parses_and_reuses_the_tree_per_version() {
        let mut document = document();
        let tree = document.reparse("(define x 1)\n", 1).expect("tree");
        assert_eq!(tree.root_node().kind(), "program");
        assert!(!tree.root_node().has_error());

        let first = document.tree().unwrap() as *const Tree;
        let again = document.reparse("(define x 2)\n", 1).expect("cached tree");
        assert!(std::ptr::eq(first, again));

        let tree = document.reparse("(define x 2)\n", 2).expect("tree");
        assert_eq!(tree.root_node().named_child_count(), 1);
    }

    #[test]
    fn empty_text_after_content_stays_in_bounds() {
        let mut document = document();
        document.reparse("(define x 1)", 1).expect("tree");
        let tree = document.reparse("", 2).expect("empty tree");
        let range = tree.root_node().byte_range();
        assert_eq!(range.end, 0, "stale root range: {range:?}");
    }

    #[test]
    fn increments_match_a_cold_parse() {
        let mut incremental = document();
        let mut cold = document();
        let steps = [
            "",
            "(",
            "(define",
            "(define x 1)",
            "(define x 1) ; note",
            "(define x 1) ; note 😀",
            "(define x 1)",
            "",
            "(display \"héllo\")",
            "(display \"héllo\")",
        ];
        for (index, text) in steps.iter().enumerate() {
            let version = index as u64;
            let incremental_tree = incremental
                .reparse(text, version)
                .expect("incremental tree")
                .clone();
            let cold_tree = cold.reparse(text, version).expect("cold tree").clone();
            assert_eq!(
                incremental_tree.root_node().to_sexp(),
                cold_tree.root_node().to_sexp(),
                "step {index} diverged for {text:?}"
            );
        }
    }

    #[test]
    fn unterminated_forms_still_produce_a_tree() {
        let mut document = document();
        let tree = document.reparse("(define (f", 1).expect("tree");
        assert!(tree.root_node().has_error());
    }

    #[test]
    fn document_remembers_its_language() {
        let document = document();
        assert_eq!(document.language_id(), "scheme");
    }

    #[test]
    fn windowed_parses_match_a_cold_parse_of_the_slice() {
        let source = "(define (f x) (+ x 1))\n(define (g) 2)\n";
        let start = source.find("(define (g)").unwrap();
        let window = CharRange::new(CharPos::new(start), CharPos::new(source.chars().count()));
        let slice = &source[start..];

        let mut windowed = document();
        let tree = windowed
            .reparse_window(slice, window, 1)
            .expect("tree")
            .root_node()
            .to_sexp();
        assert_eq!(windowed.window(), window);

        let mut cold = document();
        let cold_tree = cold
            .reparse(slice, 1)
            .expect("cold tree")
            .root_node()
            .to_sexp();
        assert_eq!(tree, cold_tree);

        let mut edited = slice.to_string();
        edited.insert(5, 'x');
        let tree = windowed
            .reparse_window(&edited, window, 2)
            .expect("edited tree")
            .root_node()
            .to_sexp();
        let cold_tree = cold
            .reparse(&edited, 2)
            .expect("cold edited tree")
            .root_node()
            .to_sexp();
        assert_eq!(tree, cold_tree);
    }
}
