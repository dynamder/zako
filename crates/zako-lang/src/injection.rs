//! Injection consumer: turn an `injections` query into `(language, range)`
//! facts. The Rust side does not load child grammars yet; the consumer is
//! deliberately separate from the query engine so that adding child trees is a
//! later change in one place.

use zako_core::pos::CharRange;

use crate::profile::{LanguageError, LanguageProfile};
use crate::query::QueryEngine;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InjectionRange {
    pub language: String,
    pub range: CharRange,
}

pub fn injections(
    engine: &mut QueryEngine,
    profile: &LanguageProfile,
    tree: &tree_sitter::Tree,
    text: &str,
) -> Result<Vec<InjectionRange>, LanguageError> {
    let Some(source) = profile.query("injections") else {
        return Ok(Vec::new());
    };
    let matches = engine.run(profile, "injections", source, tree, text, None)?;
    let mut injections = Vec::new();
    for found in matches {
        let language = found
            .captures
            .iter()
            .find(|capture| capture.name == "injection.language")
            .map(|capture| slice(text, capture.range))
            .or_else(|| {
                found
                    .metadata
                    .properties
                    .iter()
                    .find(|(key, _)| key.starts_with("injection.language"))
                    .and_then(|(_, value)| value.clone())
            });
        let Some(language) = language else {
            continue;
        };
        let Some(content) = found
            .captures
            .iter()
            .find(|capture| capture.name == "injection.content")
        else {
            continue;
        };
        injections.push(InjectionRange {
            language,
            range: content.range,
        });
    }
    Ok(injections)
}

fn slice(text: &str, range: CharRange) -> String {
    text.chars()
        .skip(range.start.get())
        .take(range.end.get().saturating_sub(range.start.get()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::Document;
    use zako_core::pos::CharPos;

    #[test]
    fn captures_language_and_content_from_the_same_match() {
        let mut profile = crate::scheme::profile();
        profile.queries.insert(
            "injections".to_string(),
            "((list (symbol) @injection.language (string) @injection.content))".to_string(),
        );
        let mut document = Document::new(profile.grammar.language(), profile.id.clone()).unwrap();
        let text = "(scheme \"code\")";
        let tree = document.reparse(text, 1).unwrap();
        let mut engine = QueryEngine::default();
        let found = injections(&mut engine, &profile, tree, text).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].language, "scheme");
        assert_eq!(found[0].range.start, CharPos::new(8));
        assert_eq!(found[0].range.end, CharPos::new(14));
    }
}
