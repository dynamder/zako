//! Symbol consumer for a `symbols` query, used by imenu-style commands.
//!
//! Query protocol: `@symbol` (or `@symbol.<kind>`) marks the definition range;
//! `@name` optionally marks the name. Without `@name`, the first line of the
//! definition is used.

use zako_core::pos::CharRange;

use crate::profile::{LanguageError, LanguageProfile};
use crate::query::QueryEngine;
use crate::tree::text_slice;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Symbol {
    pub name: String,
    pub kind: String,
    pub range: CharRange,
    pub selection: Option<CharRange>,
}

pub fn symbols(
    engine: &mut QueryEngine,
    profile: &LanguageProfile,
    tree: &tree_sitter::Tree,
    text: &str,
) -> Result<Vec<Symbol>, LanguageError> {
    let Some(source) = profile.query("symbols") else {
        return Ok(Vec::new());
    };
    let matches = engine.run(profile, "symbols", source, tree, text, None)?;
    let mut symbols = Vec::new();
    for found in matches {
        let Some(definition) = found
            .captures
            .iter()
            .find(|capture| capture.name == "symbol" || capture.name.starts_with("symbol."))
        else {
            continue;
        };
        let name_capture = found
            .captures
            .iter()
            .find(|capture| capture.name == "name" || capture.name == "symbol.name");
        let kind = if definition.name == "symbol" {
            definition.kind.clone()
        } else {
            definition
                .name
                .strip_prefix("symbol.")
                .unwrap_or(&definition.kind)
                .to_string()
        };
        let name = match name_capture {
            Some(capture) => text_slice(text, capture.range),
            None => text_slice(text, definition.range)
                .lines()
                .next()
                .unwrap_or("")
                .trim()
                .to_string(),
        };
        if name.is_empty() {
            continue;
        }
        symbols.push(Symbol {
            name,
            kind,
            range: definition.range,
            selection: name_capture.map(|capture| capture.range),
        });
    }
    Ok(symbols)
}

pub fn at(
    engine: &mut QueryEngine,
    profile: &LanguageProfile,
    tree: &tree_sitter::Tree,
    text: &str,
    position: zako_core::pos::CharPos,
) -> Result<Option<Symbol>, LanguageError> {
    Ok(symbols(engine, profile, tree, text)?
        .into_iter()
        .filter(|symbol| symbol.range.start <= position && position <= symbol.range.end)
        .min_by_key(|symbol| symbol.range.end.get() - symbol.range.start.get()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::Document;
    use zako_core::pos::CharPos;

    #[test]
    fn name_capture_becomes_the_symbol_name() {
        let mut profile = crate::scheme::profile();
        profile.queries.insert(
            "symbols".to_string(),
            "((list . (symbol) @name) @symbol)".to_string(),
        );
        let mut document = Document::new(profile.grammar.language(), profile.id.clone()).unwrap();
        let text = "(define (f x) x)";
        let tree = document.reparse(text, 1).unwrap();
        let mut engine = QueryEngine::default();
        let symbols = symbols(&mut engine, &profile, tree, text).unwrap();
        let found = symbols
            .iter()
            .find(|symbol| symbol.name == "define")
            .expect("define symbol");
        assert_eq!(found.kind, "list");
        assert_eq!(
            found.range,
            CharRange::new(CharPos::new(0), CharPos::new(text.chars().count()))
        );
        assert_eq!(
            found.selection,
            Some(CharRange::new(CharPos::new(1), CharPos::new(7)))
        );
    }

    #[test]
    fn symbol_kind_can_come_from_the_capture_name() {
        let mut profile = crate::scheme::profile();
        profile.queries.insert(
            "symbols".to_string(),
            "((list . (symbol) @name) @symbol.function)".to_string(),
        );
        let mut document = Document::new(profile.grammar.language(), profile.id.clone()).unwrap();
        let tree = document.reparse("(f x)", 1).unwrap();
        let mut engine = QueryEngine::default();
        let symbols = symbols(&mut engine, &profile, tree, "(f x)").unwrap();
        assert_eq!(symbols[0].kind, "function");
        assert!(
            at(&mut engine, &profile, tree, "(f x)", CharPos::new(2))
                .unwrap()
                .is_some()
        );
    }
}
