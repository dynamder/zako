//! Scheme grammar descriptor.

use crate::Language;

pub const LANGUAGE: Language = Language {
    id: "scheme",
    extensions: &[".scm", ".ss", ".sld", ".sls"],
    grammar: || tree_sitter_scheme::LANGUAGE.into(),
    highlights: include_str!("../queries/scheme/highlights.scm"),
};
