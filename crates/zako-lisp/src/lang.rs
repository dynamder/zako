//! Per-buffer parsing and highlighting.
//!
//! Owned by the owner thread (behind a mutex only because natives reach it
//! through `Arc<Runtime>`). Parsing happens under the editor lock for now; the
//! buffer text is small and `zako-lang` only reads a snapshot.

use std::collections::HashMap;

use zako_core::highlight::HighlightLayer;
use zako_core::ids::BufferId;
use zako_core::pos::CharRange;
use zako_core::{Buffer, Editor};
use zako_lang::Tree;
use zako_lang::highlight::Highlighter;
use zako_lang::parse::Document;
use zako_lang::{Language, language_for_id, language_for_path};

/// Above this size highlighting is skipped: the parse budget is per keystroke.
const MAX_HIGHLIGHT_CHARS: usize = 500_000;

#[derive(Default)]
pub struct LangState {
    documents: HashMap<BufferId, Document>,
    highlighters: HashMap<&'static str, Highlighter>,
}

impl LangState {
    /// Re-highlight every buffer whose version moved. Cheap when nothing
    /// changed: the layer remembers the version it was built from.
    pub fn refresh(&mut self, editor: &mut Editor) {
        // Highlighting is viewport-scoped: only what is on screen is queried
        // again, so cost tracks the window instead of the file size.
        let mut visible: HashMap<BufferId, CharRange> = HashMap::new();
        for (_, window) in editor.windows() {
            let Some(buffer) = editor.buffer(window.buffer()).ok() else {
                continue;
            };
            let range = visible_range(buffer, window);
            let entry = visible.get_mut(&window.buffer());
            match entry {
                Some(current) => {
                    current.start = current.start.min(range.start);
                    current.end = current.end.max(range.end);
                }
                None => {
                    visible.insert(window.buffer(), range);
                }
            }
        }

        for id in editor.buffer_ids().collect::<Vec<_>>() {
            match visible.get(&id) {
                Some(range) => self.refresh_buffer(id, editor, *range),
                None => {
                    if let Ok(buffer) = editor.buffer_mut(id) {
                        buffer.highlight = None;
                    }
                }
            }
        }
    }

    /// Reparse the buffer when its version moved, then run `f` on the tree.
    ///
    /// Used by indentation and structural navigation: they must never see a
    /// stale tree after an edit.
    pub fn with_tree<T>(
        &mut self,
        id: BufferId,
        buffer: &Buffer,
        f: impl FnOnce(&Tree, &str) -> T,
    ) -> Option<T> {
        let language = buffer_language(buffer)?;
        let text = buffer.rope().to_string();
        let document = self
            .documents
            .entry(id)
            .or_insert_with(|| Document::new((language.grammar)()));
        let tree = document.reparse(&text, buffer.version)?;
        Some(f(tree, &text))
    }

    fn refresh_buffer(&mut self, id: BufferId, editor: &mut Editor, range: CharRange) {
        let language = match editor.buffer(id) {
            Ok(buffer) => buffer_language(buffer),
            Err(_) => return,
        };
        let Some(language) = language else {
            if let Ok(buffer) = editor.buffer_mut(id) {
                buffer.highlight = None;
            }
            return;
        };
        let (version, text, oversized, covered) = match editor.buffer(id) {
            Ok(buffer) => (
                buffer.version,
                buffer.rope().to_string(),
                buffer.rope().len_chars() > MAX_HIGHLIGHT_CHARS,
                buffer
                    .highlight
                    .as_ref()
                    .is_some_and(|layer| layer.is_current(buffer.version) && layer.covers(range)),
            ),
            Err(_) => return,
        };
        if oversized {
            if let Ok(buffer) = editor.buffer_mut(id) {
                buffer.highlight = None;
            }
            return;
        }
        if covered {
            return;
        }

        let LangState {
            documents,
            highlighters,
        } = self;
        let highlighter = highlighters
            .entry(language.id)
            .or_insert_with(|| Highlighter::new(language));
        let document = documents
            .entry(id)
            .or_insert_with(|| Document::new((language.grammar)()));
        let Some(tree) = document.reparse(&text, version) else {
            return;
        };
        let runs = highlighter.runs(tree, &text, &editor.faces, Some(range));
        if let Ok(buffer) = editor.buffer_mut(id) {
            buffer.highlight = Some(HighlightLayer {
                runs,
                version,
                covered: range,
            });
        }
    }
}

/// Char range of the lines the window shows, plus one line of margin so
/// scrolling by a line does not always trigger a re-query.
fn visible_range(buffer: &Buffer, window: &zako_core::Window) -> CharRange {
    let start_line = buffer.char_line(window.start());
    let rows = window.text_rows() + 1;
    let end_line = (start_line + rows).min(buffer.line_count().saturating_sub(1));
    let (from, _) = buffer.line_bounds(start_line);
    let (_, to) = buffer.line_bounds(end_line);
    CharRange::new(from, to.max(from))
}

/// Explicit buffer language wins; otherwise infer from the file extension.
pub fn buffer_language(buffer: &Buffer) -> Option<&'static Language> {
    if let Some(id) = buffer.language.as_deref() {
        if let Some(language) = language_for_id(id) {
            return Some(language);
        }
    }
    let path = buffer.file.as_ref()?.to_string_lossy().into_owned();
    language_for_path(&path)
}
