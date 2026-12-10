//! Text-object consumer.
//!
//! Query protocol: captures named `<object>.inner` / `<object>.outer`. The
//! consumer does not impose a fixed set of objects; commands discover names
//! from the query result.

use zako_core::pos::CharRange;

use crate::profile::{LanguageError, LanguageProfile};
use crate::query::QueryEngine;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextObject {
    pub object: String,
    pub inner: bool,
    pub range: CharRange,
    pub kind: String,
}

pub fn textobjects(
    engine: &mut QueryEngine,
    profile: &LanguageProfile,
    tree: &tree_sitter::Tree,
    text: &str,
) -> Result<Vec<TextObject>, LanguageError> {
    let Some(source) = profile.query("textobjects") else {
        return Ok(Vec::new());
    };
    let matches = engine.run(profile, "textobjects", source, tree, text, None)?;
    let mut objects = Vec::new();
    for found in matches {
        for capture in found.captures {
            let Some((object, inner)) = split_capture(&capture.name) else {
                continue;
            };
            objects.push(TextObject {
                object: object.to_string(),
                inner,
                range: capture.range,
                kind: capture.kind,
            });
        }
    }
    Ok(objects)
}

fn split_capture(name: &str) -> Option<(&str, bool)> {
    if let Some(object) = name.strip_suffix(".inner") {
        (!object.is_empty()).then_some((object, true))
    } else if let Some(object) = name.strip_suffix(".outer") {
        (!object.is_empty()).then_some((object, false))
    } else {
        None
    }
}

/// Names available at a position, used by command completion.
pub fn names_at(
    engine: &mut QueryEngine,
    profile: &LanguageProfile,
    tree: &tree_sitter::Tree,
    text: &str,
    position: zako_core::pos::CharPos,
) -> Result<Vec<String>, LanguageError> {
    let mut names: Vec<String> = textobjects(engine, profile, tree, text)?
        .into_iter()
        .filter(|object| contains(object.range, position))
        .map(|object| object.object)
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

pub fn at(
    engine: &mut QueryEngine,
    profile: &LanguageProfile,
    tree: &tree_sitter::Tree,
    text: &str,
    position: zako_core::pos::CharPos,
    object: &str,
    inner: bool,
) -> Result<Option<TextObject>, LanguageError> {
    let objects = textobjects(engine, profile, tree, text)?;
    let smallest = |wanted_inner: bool| {
        objects
            .iter()
            .filter(|candidate| {
                candidate.object == object
                    && candidate.inner == wanted_inner
                    && contains(candidate.range, position)
            })
            .min_by_key(|candidate| candidate.range.end.get() - candidate.range.start.get())
            .cloned()
    };
    // Many grammars only define outer objects. Falling back to outer keeps
    // `inner` commands useful without forcing every query author to duplicate.
    Ok(smallest(inner).or_else(|| if inner { smallest(false) } else { None }))
}

fn contains(range: CharRange, position: zako_core::pos::CharPos) -> bool {
    range.start <= position && position <= range.end
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::Document;
    use crate::tree::text_slice;
    use zako_core::pos::CharPos;

    #[test]
    fn captures_become_named_inner_and_outer_objects() {
        let mut profile = crate::scheme::profile();
        profile.queries.insert(
            "textobjects".to_string(),
            "(list) @list.outer\n(symbol) @symbol.outer".to_string(),
        );
        let mut document = Document::new(profile.grammar.language(), profile.id.clone()).unwrap();
        let text = "(hello)";
        let tree = document.reparse(text, 1).unwrap();
        let mut engine = QueryEngine::default();
        let objects = textobjects(&mut engine, &profile, tree, text).unwrap();
        assert!(objects.iter().any(|object| {
            object.object == "list"
                && !object.inner
                && object.range == CharRange::new(CharPos::new(0), CharPos::new(7))
        }));
        assert!(
            objects
                .iter()
                .any(|object| object.object == "symbol" && !object.inner)
        );
    }

    #[test]
    fn inner_falls_back_to_outer() {
        let mut profile = crate::scheme::profile();
        profile
            .queries
            .insert("textobjects".to_string(), "(list) @list.outer".to_string());
        let mut document = Document::new(profile.grammar.language(), profile.id.clone()).unwrap();
        let text = "(hello)";
        let tree = document.reparse(text, 1).unwrap();
        let mut engine = QueryEngine::default();
        let found = at(
            &mut engine,
            &profile,
            tree,
            text,
            CharPos::new(3),
            "list",
            true,
        )
        .unwrap()
        .expect("outer fallback");
        assert!(!found.inner);
    }

    #[test]
    fn text_slice_uses_char_indices() {
        assert_eq!(
            text_slice("a😀b", CharRange::new(CharPos::new(1), CharPos::new(2))),
            "😀"
        );
    }
}
