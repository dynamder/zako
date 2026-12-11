//! Highlight consumer.
//!
//! Query execution lives in [`crate::query::QueryEngine`]; this module only
//! turns captures into face runs using the profile's capture→face table.

use std::collections::HashMap;

use zako_core::face::FaceTable;
use zako_core::highlight::HighlightRun;
use zako_core::pos::SourcePos;
use zako_core::pos::CharRange;

use crate::profile::{LanguageError, LanguageProfile};
use crate::query::QueryEngine;

/// Capture name → face name comes from the profile. Unknown captures are
/// simply not painted, which makes adding a grammar capture a no-op until a
/// face is chosen for it.
pub struct Highlighter {
    query_name: String,
    capture_faces: HashMap<String, String>,
}

impl Highlighter {
    pub fn new(profile: &LanguageProfile) -> Result<Self, LanguageError> {
        if profile.query("highlights").is_none() {
            return Err(LanguageError::new(format!(
                "language `{}` has no highlights query",
                profile.id
            )));
        }
        Ok(Self {
            query_name: "highlights".to_string(),
            capture_faces: profile.capture_faces.clone(),
        })
    }

    /// Highlight one parsed buffer.
    ///
    /// Text predicates (`#match?`, `#eq?`) are evaluated by the query cursor
    /// itself, so keywords and builtins are filtered correctly.
    /// `range` is in char indices; only matches inside it are evaluated, so
    /// the cost follows the viewport instead of the file size.
    pub fn runs(
        &self,
        engine: &mut QueryEngine,
        profile: &LanguageProfile,
        tree: &tree_sitter::Tree,
        text: &str,
        faces: &FaceTable,
        range: Option<CharRange>,
    ) -> Result<Vec<HighlightRun>, LanguageError> {
        let source = profile.query(&self.query_name).ok_or_else(|| {
            LanguageError::new(format!(
                "language `{}` has no {} query",
                profile.id, self.query_name
            ))
        })?;
        let matches = engine.run(profile, &self.query_name, source, tree, text, range)?;

        let mut runs: Vec<HighlightRun> = Vec::new();
        for found in matches {
            for capture in found.captures {
                let Some(face_name) = self.capture_faces.get(&capture.name) else {
                    continue;
                };
                let Some(face) = faces.id(face_name) else {
                    continue;
                };
                if capture.range.start < capture.range.end {
                    runs.push(HighlightRun {
                        start: SourcePos::new(capture.range.start.get()),
                        end: SourcePos::new(capture.range.end.get()),
                        face,
                    });
                }
            }
        }
        Ok(normalise(runs))
    }
}

/// Merge runs from several consumers/languages into the paint order the
/// renderer expects. Later runs win on overlap.
pub fn merge_runs(runs: Vec<HighlightRun>) -> Vec<HighlightRun> {
    normalise(runs)
}

/// Sort outer-before-inner and merge adjacent runs with the same face.
///
/// The renderer paints runs in order into character slots, so "later wins" turns
/// the sort order into layering: a `(list ...)` function capture is painted
/// first, the inner `symbol` capture on top.
fn normalise(mut runs: Vec<HighlightRun>) -> Vec<HighlightRun> {
    runs.sort_by(|a, b| a.start.cmp(&b.start).then(b.end.cmp(&a.end)));

    let mut merged: Vec<HighlightRun> = Vec::with_capacity(runs.len());
    for run in runs {
        if let Some(last) = merged.last_mut() {
            if last.face == run.face && run.start <= last.end {
                last.end = last.end.max(run.end);
                continue;
            }
        }
        merged.push(run);
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::Document;
    use zako_core::face::{Face, FaceTable};

    fn faces() -> FaceTable {
        let mut table = FaceTable::default();
        for name in [
            "keyword",
            "string",
            "comment",
            "number",
            "constant",
            "function",
            "variable",
            "operator",
            "delimiter",
        ] {
            table.define(name, Face::default());
        }
        table
    }

    fn highlight(text: &str) -> (Vec<HighlightRun>, FaceTable) {
        let faces = faces();
        let profile = crate::scheme::profile();
        let mut document = Document::new(profile.grammar.language(), profile.id.clone()).unwrap();
        let tree = document.reparse(text, 1).expect("tree");
        let highlighter = Highlighter::new(&profile).expect("highlighter");
        let mut engine = QueryEngine::default();
        (
            highlighter
                .runs(&mut engine, &profile, tree, text, &faces, None)
                .expect("runs"),
            faces,
        )
    }

    fn slice<'a>(text: &'a str, run: &HighlightRun) -> &'a str {
        let start = text
            .char_indices()
            .nth(run.start.get())
            .map(|(b, _)| b)
            .unwrap_or(0);
        let end = text
            .char_indices()
            .nth(run.end.get())
            .map(|(b, _)| b)
            .unwrap_or(text.len());
        &text[start..end]
    }

    #[test]
    fn keywords_strings_and_comments_get_faces() {
        let text = "; note\n(define x \"hi\")\n";
        let (runs, faces) = highlight(text);

        let has = |needle: &str, face: &str| {
            runs.iter()
                .any(|run| slice(text, run) == needle && run.face == faces.id(face).unwrap())
        };
        assert!(has("define", "keyword"), "keyword missing: {runs:?}");
        assert!(has("\"hi\"", "string"), "string missing: {runs:?}");
        assert!(has("; note", "comment"), "comment missing: {runs:?}");
    }

    #[test]
    fn builtin_calls_and_operators_are_distinguished() {
        let text = "(+ 1 2)\n(display 1)\n";
        let (runs, faces) = highlight(text);
        let texts: Vec<(&str, u16)> = runs
            .iter()
            .map(|run| (slice(text, run), run.face.0))
            .collect();

        let operator = faces.id("operator").unwrap().0;
        let builtin = faces.id("function").unwrap().0;
        assert!(
            texts
                .iter()
                .any(|(text, face)| *text == "+" && *face == operator),
            "operator missing: {texts:?}"
        );
        assert!(
            texts
                .iter()
                .any(|(text, face)| *text == "display" && *face == builtin),
            "builtin missing: {texts:?}"
        );
    }

    #[test]
    fn unknown_captures_and_missing_faces_are_skipped() {
        let text = "(define x 1)\n";
        let mut faces = FaceTable::default();
        faces.define("keyword", Face::default());
        let profile = crate::scheme::profile();
        let mut document = Document::new(profile.grammar.language(), profile.id.clone()).unwrap();
        let tree = document.reparse(text, 1).expect("tree");
        let mut engine = QueryEngine::default();
        let runs = Highlighter::new(&profile)
            .expect("highlighter")
            .runs(&mut engine, &profile, tree, text, &faces, None)
            .expect("runs");

        assert!(!runs.is_empty());
        assert!(
            runs.iter()
                .all(|run| run.face == faces.id("keyword").unwrap())
        );
    }

    #[test]
    fn empty_text_has_no_runs() {
        let (runs, _) = highlight("");
        assert!(runs.is_empty());
    }

    #[test]
    fn runs_are_sorted_and_merged() {
        let text = "(define (f x) x)\n";
        let (runs, _) = highlight(text);
        for pair in runs.windows(2) {
            assert!(pair[0].start <= pair[1].start);
        }
        for pair in runs.windows(2) {
            let merged = pair[0].face == pair[1].face && pair[1].start <= pair[0].end;
            assert!(!merged, "adjacent runs should have been merged: {pair:?}");
        }
    }
}
