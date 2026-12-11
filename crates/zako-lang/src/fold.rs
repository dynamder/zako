//! Fold consumer: a `folds` query emits ranges; this module turns them into
//! line facts. Scheme's `fold-toggle` turns a range into a virtual `Replace`
//! span, so the renderer hides lines without changing the source text.

use crate::profile::{LanguageError, LanguageProfile};
use crate::query::QueryEngine;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoldRange {
    pub start_line: usize,
    pub end_line: usize,
    pub kind: String,
}

pub fn folds(
    engine: &mut QueryEngine,
    profile: &LanguageProfile,
    tree: &tree_sitter::Tree,
    text: &str,
) -> Result<Vec<FoldRange>, LanguageError> {
    let Some(source) = profile.query("folds") else {
        return Ok(Vec::new());
    };
    let matches = engine.run(profile, "folds", source, tree, text, None)?;
    let lines = LineIndex::new(text);
    let mut folds = Vec::new();
    for found in matches {
        for capture in found.captures {
            if capture.name != "fold" && !capture.name.starts_with("fold.") {
                continue;
            }
            let start_line = lines.line_at(capture.range.start);
            // A range ending at the start of a line folds through the previous
            // line, not into the line that starts at its end.
            let end_pos = if capture.range.end > capture.range.start {
                zako_core::pos::CharPos::new(capture.range.end.get() - 1)
            } else {
                capture.range.end
            };
            let end_line = lines.line_at(end_pos);
            if end_line <= start_line {
                continue;
            }
            let kind = if capture.name == "fold" {
                capture.kind
            } else {
                capture
                    .name
                    .strip_prefix("fold.")
                    .unwrap_or(&capture.kind)
                    .to_string()
            };
            folds.push(FoldRange {
                start_line,
                end_line,
                kind,
            });
        }
    }
    folds.sort_by(|a, b| {
        a.start_line
            .cmp(&b.start_line)
            .then(b.end_line.cmp(&a.end_line))
    });
    folds.dedup();
    Ok(folds)
}

struct LineIndex {
    starts: Vec<usize>,
}

impl LineIndex {
    fn new(text: &str) -> Self {
        let mut starts = vec![0];
        for (index, character) in text.chars().enumerate() {
            if character == '\n' {
                starts.push(index + 1);
            }
        }
        Self { starts }
    }

    fn line_at(&self, position: zako_core::pos::CharPos) -> usize {
        self.starts
            .partition_point(|start| *start <= position.get())
            .saturating_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse::Document;

    #[test]
    fn folds_are_line_ranges_and_one_liners_are_skipped() {
        let mut profile = crate::scheme::profile();
        profile
            .queries
            .insert("folds".to_string(), "(list) @fold".to_string());
        let mut document = Document::new(profile.grammar.language(), profile.id.clone()).unwrap();
        let text = "(a\n b)\n(c)\n";
        let tree = document.reparse(text, 1).unwrap();
        let mut engine = QueryEngine::default();
        let folds = folds(&mut engine, &profile, tree, text).unwrap();
        assert_eq!(folds.len(), 1);
        assert_eq!((folds[0].start_line, folds[0].end_line), (0, 1));
        assert_eq!(folds[0].kind, "list");
    }

    #[test]
    fn no_fold_query_is_empty_not_an_error() {
        let profile = crate::scheme::profile();
        let mut document = Document::new(profile.grammar.language(), profile.id.clone()).unwrap();
        let tree = document.reparse("(a)", 1).unwrap();
        let mut engine = QueryEngine::default();
        assert!(
            folds(&mut engine, &profile, tree, "(a)")
                .unwrap()
                .is_empty()
        );
    }
}
