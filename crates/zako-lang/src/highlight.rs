//! Query-driven syntax highlighting.
//!
//! The output is `zako_core::HighlightRun`, in char indices, with faces resolved
//! through the editor's `FaceTable`. Capture names are the only language policy
//! that lives here; colours stay in Scheme.

use tree_sitter::{Query, QueryCursor, StreamingIterator};
use zako_core::face::FaceTable;
use zako_core::highlight::HighlightRun;
use zako_core::pos::{CharPos, CharRange};

use crate::Language;

/// Capture name → face name. Unknown captures are simply not painted, which
/// makes adding a grammar capture a no-op until a face is chosen for it.
pub fn face_name(capture: &str) -> Option<&'static str> {
    Some(match capture {
        "keyword" => "keyword",
        "string" => "string",
        "escape" => "string",
        "comment" => "comment",
        "number" => "number",
        "constant" | "constant.builtin" => "constant",
        "function" | "function.builtin" => "function",
        "variable" => "variable",
        "operator" => "operator",
        "punctuation.bracket" | "punctuation.delimiter" => "delimiter",
        "type" => "type",
        _ => return None,
    })
}

pub struct Highlighter {
    query: Query,
    /// Capture index → face name, precomputed once per grammar.
    capture_faces: Vec<Option<&'static str>>,
}

impl Highlighter {
    pub fn new(language: &Language) -> Self {
        let grammar = (language.grammar)();
        let query = Query::new(&grammar, language.highlights)
            .expect("highlight query must match its grammar");
        let capture_faces = query
            .capture_names()
            .iter()
            .map(|name| face_name(name))
            .collect();
        Self {
            query,
            capture_faces,
        }
    }

    /// Highlight one parsed buffer.
    ///
    /// Text predicates (`#match?`, `#eq?`) are evaluated by the query cursor
    /// itself, so keywords and builtins are filtered correctly.
    /// `range` is in char indices; only matches inside it are evaluated, so
    /// the cost follows the viewport instead of the file size.
    pub fn runs(
        &self,
        tree: &tree_sitter::Tree,
        text: &str,
        faces: &FaceTable,
        range: Option<CharRange>,
    ) -> Vec<HighlightRun> {
        let mut boundaries: Vec<usize> = text.char_indices().map(|(byte, _)| byte).collect();
        boundaries.push(text.len());
        let to_char =
            |byte: usize| CharPos::new(boundaries.partition_point(|&boundary| boundary < byte));

        let mut cursor = QueryCursor::new();
        if let Some(range) = &range {
            let from = boundaries[range.start.get().min(boundaries.len() - 1)];
            let to = boundaries[range.end.get().min(boundaries.len() - 1)];
            if from < to {
                cursor.set_byte_range(from..to);
            } else {
                return Vec::new();
            }
        }
        let mut matches = cursor.matches(&self.query, tree.root_node(), text.as_bytes());
        let mut runs: Vec<HighlightRun> = Vec::new();

        while let Some(query_match) = matches.next() {
            for capture in query_match.captures {
                let Some(Some(face_name)) = self.capture_faces.get(capture.index as usize) else {
                    continue;
                };
                let Some(face) = faces.id(face_name) else {
                    continue;
                };
                let start = to_char(capture.node.start_byte());
                let end = to_char(capture.node.end_byte());
                if start < end {
                    runs.push(HighlightRun { start, end, face });
                }
            }
        }

        normalise(runs)
    }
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
    use crate::scheme::LANGUAGE;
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
        let mut document = Document::new((LANGUAGE.grammar)());
        let tree = document.reparse(text, 1).expect("tree");
        let highlighter = Highlighter::new(&LANGUAGE);
        (highlighter.runs(tree, text, &faces, None), faces)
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
        let mut document = Document::new((LANGUAGE.grammar)());
        let tree = document.reparse(text, 1).expect("tree");
        let runs = Highlighter::new(&LANGUAGE).runs(tree, text, &faces, None);

        assert!(!runs.is_empty());
        assert!(
            runs.iter()
                .all(|run| run.face == faces.id("keyword").unwrap())
        );
    }

    #[test]
    #[ignore = "timing probe, run with --ignored --nocapture"]
    fn timing_probe() {
        use tree_sitter::Parser;
        for lines in [4_000usize, 17_000, 70_000] {
            let text: String = (0..lines)
                .map(|index| format!("(define (f{index} x) (+ x {index}))\n"))
                .collect();
            let mut parser = Parser::new();
            parser.set_language(&(LANGUAGE.grammar)()).unwrap();
            let cold = std::time::Instant::now();
            let mut tree = parser.parse(&text, None).expect("tree");
            let cold = cold.elapsed();

            let mut parse_time = std::time::Duration::ZERO;
            let mut drop_time = std::time::Duration::ZERO;
            for _ in 0..10 {
                let started = std::time::Instant::now();
                let next = parser.parse(&text, Some(&tree)).expect("tree");
                parse_time += started.elapsed();

                let started = std::time::Instant::now();
                drop(tree);
                drop_time += started.elapsed();
                tree = next;
            }
            println!(
                "{:>8} chars: cold {:>9.2?}, parse-same {:>8.2?}, drop-old {:>8.2?}",
                text.len(),
                cold,
                parse_time / 10,
                drop_time / 10
            );
        }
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
