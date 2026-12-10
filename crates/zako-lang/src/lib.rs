//! tree-sitter integration: language profiles, parsing, queries and consumers.
//!
//! This crate produces plain data (`zako_core::HighlightRun`,
//! `zako_core::Diagnostic`, `zako_lang::query::QueryMatch`); it never touches
//! Steel values and never holds the editor lock while parsing.

pub mod fold;
pub mod grammar;
pub mod highlight;
pub mod indent;
pub mod injection;
pub mod nav;
pub mod parse;
pub mod profile;
pub mod query;
pub mod scheme;
pub mod sexp;
pub mod symbol;
pub mod textobject;
mod tree;

pub use profile::{LanguageError, LanguageProfile, LanguageRegistry, ServerSpec};
pub use tree_sitter::{Node, Tree};
