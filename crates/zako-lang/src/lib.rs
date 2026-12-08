//! tree-sitter integration: grammar registry, parsing and highlighting.
//!
//! This crate produces plain data (`zako_core::HighlightRun`); it never touches
//! Steel values and never holds the editor lock while parsing.

pub mod highlight;
pub mod indent;
pub mod nav;
pub mod parse;
pub mod scheme;
pub mod sexp;
mod tree;

/// A language zako knows about.
///
/// Deliberately a struct rather than a trait: a language is data (grammar,
/// highlight query, extensions), and the descriptor is what Scheme will build
/// once more than one language exists.
pub struct Language {
    pub id: &'static str,
    pub extensions: &'static [&'static str],
    pub grammar: fn() -> tree_sitter::Language,
    pub highlights: &'static str,
}

/// All statically linked languages. Only Scheme for now; the list is the single
/// place a new grammar has to be named.
pub static LANGUAGES: &[Language] = &[scheme::LANGUAGE];

pub fn language_for_path(path: &str) -> Option<&'static Language> {
    let lower = path.to_ascii_lowercase();
    LANGUAGES
        .iter()
        .find(|language| language.extensions.iter().any(|ext| lower.ends_with(ext)))
}

pub fn language_for_id(id: &str) -> Option<&'static Language> {
    LANGUAGES.iter().find(|language| language.id == id)
}

/// Re-exported so consumers never need the tree-sitter crate directly.
pub use tree_sitter::Tree;
