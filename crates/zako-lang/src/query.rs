//! Generic tree-sitter query execution.
//!
//! The engine knows nothing about what a capture means. It compiles named
//! queries per language, runs them with an optional char range, and returns
//! match-grouped captures. Consumers (highlight, injection, fold, ...) interpret
//! the capture names.

use std::collections::HashMap;

use tree_sitter::{Query, QueryCursor, StreamingIterator};
use zako_core::pos::{CharPos, CharRange};

use crate::profile::{LanguageError, LanguageProfile};
use crate::tree::byte_of;

/// One capture inside a match. `name` is the query capture name, not an enum:
/// adding a language must not require a Rust change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capture {
    pub name: String,
    pub range: CharRange,
    pub kind: String,
}

/// Directive metadata attached to a pattern (for example `#set! priority 100`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QueryMetadata {
    pub properties: Vec<(String, Option<String>)>,
}

/// Captures stay grouped because consumers such as injection need
/// `@injection.language` and `@injection.content` from the same match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueryMatch {
    pub pattern: u32,
    pub captures: Vec<Capture>,
    pub metadata: QueryMetadata,
}

/// Leading-comment directives of a query source.
///
/// `inherits` pulls the same named query from other language profiles;
/// `extends` appends to the previously registered query of this profile. Both
/// are resolved once, when the profile is registered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QueryDirectives {
    pub inherits: Vec<String>,
    pub extends: bool,
}

/// Parse `; inherits: a, b` and `; extends` from the comment block before the
/// first pattern. A directive after the first pattern is ordinary commentary.
pub fn directives(source: &str) -> Result<QueryDirectives, LanguageError> {
    let mut found = QueryDirectives::default();
    for line in source.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Some(comment) = line.strip_prefix(';') else {
            break;
        };
        let comment = comment.trim();
        if comment == "extends" {
            found.extends = true;
            continue;
        }
        let Some(languages) = comment.strip_prefix("inherits:") else {
            continue;
        };
        for language in languages.split(',') {
            let language = language.trim();
            if language.is_empty() {
                return Err(LanguageError::new(
                    "query `inherits:` directive has an empty language",
                ));
            }
            if !found.inherits.iter().any(|known| known == language) {
                found.inherits.push(language.to_string());
            }
        }
    }
    Ok(found)
}

#[derive(Default)]
pub struct QueryEngine {
    cache: HashMap<QueryKey, Query>,
}

type QueryKey = (String, String, u64);

impl QueryEngine {
    pub fn clear(&mut self) {
        self.cache.clear();
    }

    /// Run a named query. `source` is the query text; callers usually pass the
    /// profile's query for `name`, but a command may pass ad-hoc query text.
    pub fn run(
        &mut self,
        profile: &LanguageProfile,
        name: &str,
        source: &str,
        tree: &tree_sitter::Tree,
        text: &str,
        range: Option<CharRange>,
    ) -> Result<Vec<QueryMatch>, LanguageError> {
        let key = query_key(profile, name, source);
        if !self.cache.contains_key(&key) {
            let grammar = profile.grammar.language();
            let query = Query::new(&grammar, source).map_err(|error| {
                LanguageError::new(format!(
                    "query `{name}` for language `{}`: {error}",
                    profile.id
                ))
            })?;
            self.cache.insert(key.clone(), query);
        }
        let query = self
            .cache
            .get(&key)
            .ok_or_else(|| LanguageError::new(format!("query cache miss for `{name}`")))?;
        let positions = TextPositions::new(text);

        let mut cursor = QueryCursor::new();
        if let Some(range) = range {
            if range.start >= range.end {
                return Ok(Vec::new());
            }
            let from = byte_of(text, range.start).get();
            let to = byte_of(text, range.end).get();
            if from >= to {
                return Ok(Vec::new());
            }
            cursor.set_byte_range(from..to);
        }

        let capture_names = query.capture_names();
        let mut matches = cursor.matches(query, tree.root_node(), text.as_bytes());
        let mut result = Vec::new();
        while let Some(found) = matches.next() {
            let mut captures = Vec::with_capacity(found.captures.len());
            for capture in found.captures {
                let name = capture_names
                    .get(capture.index as usize)
                    .copied()
                    .unwrap_or("")
                    .to_string();
                captures.push(Capture {
                    name,
                    range: CharRange::new(
                        positions.char_of(capture.node.start_byte()),
                        positions.char_of(capture.node.end_byte()),
                    ),
                    kind: capture.node.kind().to_string(),
                });
            }
            let metadata = QueryMetadata {
                properties: query
                    .property_settings(found.pattern_index)
                    .iter()
                    .map(|property| {
                        let key = property.key.to_string();
                        match property.capture_id {
                            Some(index) => (
                                format!(
                                    "{key}.{}",
                                    capture_names.get(index).copied().unwrap_or("")
                                ),
                                property.value.as_ref().map(ToString::to_string),
                            ),
                            None => (key, property.value.as_ref().map(ToString::to_string)),
                        }
                    })
                    .collect(),
            };
            result.push(QueryMatch {
                pattern: found.pattern_index as u32,
                captures,
                metadata,
            });
        }
        Ok(result)
    }
}

/// A query is identified by language, name and source text: an ad-hoc query
/// with the same name must not reuse a previously compiled pattern.
fn query_key(profile: &LanguageProfile, name: &str, source: &str) -> QueryKey {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    source.hash(&mut hasher);
    (profile.id.clone(), name.to_string(), hasher.finish())
}

/// Byte offset → char index without rebuilding the whole char table for every
/// capture. Line starts are indexed once; the column scan is bounded by one
/// line, which is what matters for viewport queries.
struct TextPositions<'a> {
    text: &'a str,
    line_starts: Vec<usize>,
    line_char_starts: Vec<usize>,
}

impl<'a> TextPositions<'a> {
    fn new(text: &'a str) -> Self {
        let mut line_starts = vec![0];
        let mut line_char_starts = vec![0];
        let mut chars = 0;
        for (index, character) in text.char_indices() {
            chars += 1;
            if character == '\n' {
                line_starts.push(index + 1);
                line_char_starts.push(chars);
            }
        }
        Self {
            text,
            line_starts,
            line_char_starts,
        }
    }

    fn char_of(&self, byte: usize) -> CharPos {
        let byte = byte.min(self.text.len());
        let line = self.line_starts.partition_point(|start| *start <= byte) - 1;
        let line_start = self.line_starts[line];
        let chars = self.text[line_start..byte].chars().count();
        CharPos::new(self.line_char_starts[line] + chars)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::Document;

    #[test]
    fn directives_are_read_from_the_leading_comment_block() {
        let parsed = directives(
            "; inherits: scheme, lisp\n;; a note\n; extends\n(list) @list\n; inherits: ignored\n",
        )
        .unwrap();
        assert_eq!(parsed.inherits, vec!["scheme", "lisp"]);
        assert!(parsed.extends);

        assert!(directives("; inherits:\n(list) @list").is_err());
        assert_eq!(
            directives("(list) @list\n; inherits: late"),
            Ok(Default::default())
        );
    }

    #[test]
    fn inherited_query_compiles_and_keeps_both_captures() {
        let mut base = crate::scheme::profile();
        base.id = "base".to_string();
        base.queries.clear();
        base.queries
            .insert("highlights".to_string(), "(list) @parent".to_string());

        let mut child = crate::scheme::profile();
        child.id = "child".to_string();
        child.queries.clear();
        child.queries.insert(
            "highlights".to_string(),
            "; inherits: base\n(symbol) @child".to_string(),
        );

        let mut registry = crate::profile::LanguageRegistry::with_builtins();
        registry.register(base);
        let child = registry.resolve_profile(child).unwrap();
        let source = child.query("highlights").expect("highlights");

        let mut document = Document::new(child.grammar.language(), child.id.clone()).unwrap();
        let text = "(a)";
        let tree = document.reparse(text, 1).unwrap();
        let mut engine = QueryEngine::default();
        let matches = engine
            .run(&child, "highlights", source, tree, text, None)
            .unwrap();
        assert!(
            matches
                .iter()
                .any(|found| found.captures.iter().any(|c| c.name == "parent"))
        );
        assert!(
            matches
                .iter()
                .any(|found| found.captures.iter().any(|c| c.name == "child"))
        );
    }

    #[test]
    fn matches_keep_captures_grouped() {
        let profile = crate::scheme::profile();
        let mut document = Document::new(profile.grammar.language(), profile.id.clone()).unwrap();
        let text = "(define (f x) x)";
        let tree = document.reparse(text, 1).unwrap();
        let source = "((list (symbol) @head) @form)";
        let mut engine = QueryEngine::default();
        let matches = engine
            .run(&profile, "test", source, tree, text, None)
            .unwrap();
        assert!(!matches.is_empty());
        assert!(
            matches
                .iter()
                .any(|found| found.captures.iter().any(|c| c.name == "form")
                    && found.captures.iter().any(|c| c.name == "head"))
        );
    }

    #[test]
    fn a_broken_query_is_an_error_not_a_panic() {
        let profile = crate::scheme::profile();
        let mut document = Document::new(profile.grammar.language(), profile.id.clone()).unwrap();
        let tree = document.reparse("(a)", 1).unwrap();
        let mut engine = QueryEngine::default();
        assert!(
            engine
                .run(&profile, "broken", "((list", tree, "(a)", None)
                .is_err()
        );
    }

    #[test]
    fn range_limits_the_matches() {
        let profile = crate::scheme::profile();
        let mut document = Document::new(profile.grammar.language(), profile.id.clone()).unwrap();
        let text = "(a)\n(b)\n(c)\n";
        let tree = document.reparse(text, 1).unwrap();
        let mut engine = QueryEngine::default();
        let matches = engine
            .run(
                &profile,
                "test",
                "(list) @list",
                tree,
                text,
                Some(CharRange::new(CharPos::new(4), CharPos::new(7))),
            )
            .unwrap();
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].captures[0].range.start, CharPos::new(4));
    }
}
