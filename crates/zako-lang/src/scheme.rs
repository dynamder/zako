//! Builtin Scheme grammar descriptor.

use std::collections::HashMap;

use crate::grammar::Grammar;
use crate::profile::LanguageProfile;

pub fn grammar() -> Grammar {
    Grammar::builtin(|| tree_sitter_scheme::LANGUAGE.into())
}

pub fn profile() -> LanguageProfile {
    let mut queries = HashMap::new();
    queries.insert(
        "highlights".to_string(),
        include_str!("../queries/scheme/highlights.scm").to_string(),
    );
    let mut capture_faces = HashMap::new();
    for (capture, face) in [
        ("keyword", "keyword"),
        ("string", "string"),
        ("escape", "string"),
        ("comment", "comment"),
        ("number", "number"),
        ("constant", "constant"),
        ("constant.builtin", "constant"),
        ("function", "function"),
        ("function.builtin", "function"),
        ("variable", "variable"),
        ("operator", "operator"),
        ("punctuation.bracket", "delimiter"),
        ("punctuation.delimiter", "delimiter"),
        ("type", "type"),
    ] {
        capture_faces.insert(capture.to_string(), face.to_string());
    }
    LanguageProfile {
        id: "scheme".to_string(),
        lsp_language_id: "scheme".to_string(),
        file_types: vec![
            ".scm".to_string(),
            ".ss".to_string(),
            ".sld".to_string(),
            ".sls".to_string(),
        ],
        grammar: grammar(),
        queries,
        capture_faces,
        servers: Vec::new(),
    }
}
