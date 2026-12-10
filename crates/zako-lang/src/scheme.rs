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
    queries.insert(
        "folds".to_string(),
        include_str!("../queries/scheme/folds.scm").to_string(),
    );
    queries.insert(
        "textobjects".to_string(),
        include_str!("../queries/scheme/textobjects.scm").to_string(),
    );
    queries.insert(
        "symbols".to_string(),
        include_str!("../queries/scheme/symbols.scm").to_string(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_consumer_queries_compile_and_match() {
        let profile = profile();
        let mut document =
            crate::parse::Document::new(profile.grammar.language(), profile.id.clone())
                .expect("document");
        let text = "(define (f x)\n  (+ x 1))\n";
        let tree = document.reparse(text, 1).expect("tree");
        let mut engine = crate::query::QueryEngine::default();

        let folds = crate::fold::folds(&mut engine, &profile, tree, text).expect("folds");
        assert!(!folds.is_empty());

        let objects =
            crate::textobject::textobjects(&mut engine, &profile, tree, text).expect("textobjects");
        assert!(objects.iter().any(|object| object.object == "list"));

        let symbols = crate::symbol::symbols(&mut engine, &profile, tree, text).expect("symbols");
        assert!(symbols.iter().any(|symbol| symbol.name == "define"));
    }
}
