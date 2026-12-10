//! Per-buffer parsing, queries and highlighting.
//!
//! Owned by the owner thread (behind a mutex only because natives reach it
//! through `Arc<Runtime>`). Parsing happens under the editor lock for now; the
//! buffer text is small and `zako-lang` only reads a snapshot.
//!
//! Language policy lives in `LanguageProfile` values. This module only keeps
//! runtime state: registered profiles, one parser per buffer, compiled queries
//! and the highlight consumer. A language switch rebuilds the parser rather
//! than reusing a tree from another grammar.

use std::collections::HashMap;
use std::sync::Arc;

use zako_core::highlight::HighlightLayer;
use zako_core::ids::BufferId;
use zako_core::pos::{CharPos, CharRange};
use zako_core::{Buffer, Editor};
use zako_lang::highlight::Highlighter;
use zako_lang::parse::Document;
use zako_lang::profile::{LanguageError, LanguageProfile, LanguageRegistry};
use zako_lang::query::{QueryEngine, QueryMatch};
use zako_lang::{Node, Tree};

/// Above this size highlighting is skipped: the parse budget is per keystroke.
const MAX_HIGHLIGHT_CHARS: usize = 500_000;

pub struct LangState {
    registry: LanguageRegistry,
    documents: HashMap<BufferId, Document>,
    query: QueryEngine,
    highlighters: HashMap<String, Highlighter>,
    /// `language:consumer` → error. Kept until the profile is re-registered so
    /// a broken query is reported once, not on every frame.
    errors: HashMap<String, String>,
}

impl Default for LangState {
    fn default() -> Self {
        Self {
            registry: LanguageRegistry::with_builtins(),
            documents: HashMap::new(),
            query: QueryEngine::default(),
            highlighters: HashMap::new(),
            errors: HashMap::new(),
        }
    }
}

impl LangState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register or replace a language profile. Invalid grammar/query data is
    /// reported to the caller; the previous profile stays untouched on error.
    pub fn register_language(&mut self, profile: LanguageProfile) -> Result<(), LanguageError> {
        Document::new(profile.grammar.language(), profile.id.clone())?;
        let id = profile.id.clone();
        self.registry.register(profile);
        self.documents.clear();
        self.query.clear();
        self.highlighters.clear();
        self.errors
            .retain(|key, _| !key.starts_with(&format!("{id}:")));
        Ok(())
    }

    pub fn profile(&self, id: &str) -> Option<Arc<LanguageProfile>> {
        self.registry.by_id(id)
    }

    pub fn profile_for_path(&self, path: &str) -> Option<Arc<LanguageProfile>> {
        self.registry.by_path(path)
    }

    pub fn profiles(&self) -> Vec<Arc<LanguageProfile>> {
        self.registry.iter().cloned().collect()
    }

    /// Explicit buffer language wins; otherwise infer from the file name.
    pub fn profile_for_buffer(&self, buffer: &Buffer) -> Option<Arc<LanguageProfile>> {
        if let Some(id) = buffer.language.as_deref()
            && let Some(profile) = self.registry.by_id(id)
        {
            return Some(profile);
        }
        let path = buffer.file.as_ref()?.to_string_lossy().into_owned();
        self.registry.by_path(&path)
    }

    /// `language:consumer` → message for `language-health`.
    pub fn health(&self) -> Vec<(String, String)> {
        let mut entries: Vec<(String, String)> = self
            .errors
            .iter()
            .map(|(key, message)| (key.clone(), message.clone()))
            .collect();
        entries.sort();
        entries
    }

    pub fn clear_health(&mut self) {
        self.errors.clear();
    }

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
    /// stale tree after an edit. A buffer with no profile is not an error.
    pub fn with_tree<T>(
        &mut self,
        id: BufferId,
        buffer: &Buffer,
        f: impl FnOnce(&Tree, &str) -> T,
    ) -> Result<Option<T>, LanguageError> {
        let Some(profile) = self.profile_for_buffer(buffer) else {
            return Ok(None);
        };
        let text = buffer.rope().to_string();
        let document = self.document(id, &profile, &text, buffer.version)?;
        let tree = tree_of(document)?;
        Ok(Some(f(tree, &text)))
    }

    /// Run a named query, or ad-hoc query text when `name` is not in the
    /// profile. The engine keeps queries compiled per `(language, name)`.
    pub fn run_query(
        &mut self,
        id: BufferId,
        buffer: &Buffer,
        name: &str,
        source: Option<&str>,
        range: Option<CharRange>,
    ) -> Result<Vec<QueryMatch>, LanguageError> {
        let Some(profile) = self.profile_for_buffer(buffer) else {
            return Ok(Vec::new());
        };
        let text = buffer.rope().to_string();
        let query_text = match source {
            Some(source) => source,
            None => profile.query(name).ok_or_else(|| {
                LanguageError::new(format!("language `{}` has no `{name}` query", profile.id))
            })?,
        };
        let LangState {
            documents,
            query,
            errors,
            ..
        } = self;
        let document = document_for(documents, id, &profile, &text, buffer.version)?;
        let tree = tree_of(document)?;
        let result = query.run(&profile, name, query_text, tree, &text, range);
        if let Err(error) = &result {
            errors.insert(format!("{}:{name}", profile.id), error.to_string());
        }
        result
    }

    /// Run the `injections` query and return language/range facts. Child
    /// LanguageTrees are a later phase; consumers can already use these facts.
    pub fn injections(
        &mut self,
        id: BufferId,
        buffer: &Buffer,
    ) -> Result<Vec<zako_lang::injection::InjectionRange>, LanguageError> {
        let Some(profile) = self.profile_for_buffer(buffer) else {
            return Ok(Vec::new());
        };
        let text = buffer.rope().to_string();
        let LangState {
            documents, query, ..
        } = self;
        let document = document_for(documents, id, &profile, &text, buffer.version)?;
        let tree = tree_of(document)?;
        zako_lang::injection::injections(query, &profile, tree, &text)
    }

    /// Diagnose tree-sitter errors. The message names the node kind and the
    /// range so Scheme can show a useful location without knowing tree-sitter.
    pub fn syntax_errors(
        &mut self,
        id: BufferId,
        buffer: &Buffer,
    ) -> Result<Vec<zako_core::Diagnostic>, LanguageError> {
        let Some(profile) = self.profile_for_buffer(buffer) else {
            return Ok(Vec::new());
        };
        let text = buffer.rope().to_string();
        let document = self.document(id, &profile, &text, buffer.version)?;
        let tree = tree_of(document)?;
        let mut diagnostics = Vec::new();
        collect_errors(tree.root_node(), &text, &mut diagnostics);
        Ok(diagnostics)
    }

    fn document<'a>(
        &'a mut self,
        id: BufferId,
        profile: &LanguageProfile,
        text: &str,
        version: u64,
    ) -> Result<&'a mut Document, LanguageError> {
        document_for(&mut self.documents, id, profile, text, version)
    }

    fn refresh_buffer(&mut self, id: BufferId, editor: &mut Editor, range: CharRange) {
        let Some((profile, version, text, oversized, covered)) = ({
            match editor.buffer(id) {
                Ok(buffer) => self.profile_for_buffer(buffer).map(|profile| {
                    (
                        profile,
                        buffer.version,
                        buffer.rope().to_string(),
                        buffer.rope().len_chars() > MAX_HIGHLIGHT_CHARS,
                        buffer.highlight.as_ref().is_some_and(|layer| {
                            layer.is_current(buffer.version) && layer.covers(range)
                        }),
                    )
                }),
                Err(_) => None,
            }
        }) else {
            if let Ok(buffer) = editor.buffer_mut(id) {
                buffer.highlight = None;
            }
            return;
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
            query,
            highlighters,
            errors,
            ..
        } = self;

        let health_key = format!("{}:highlights", profile.id);
        if errors.contains_key(&health_key) {
            if let Ok(buffer) = editor.buffer_mut(id) {
                buffer.highlight = None;
            }
            return;
        }

        let highlighter = match highlighters.entry(profile.id.clone()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => match Highlighter::new(&profile) {
                Ok(highlighter) => entry.insert(highlighter),
                Err(error) => {
                    errors.insert(format!("{}:highlights", profile.id), error.to_string());
                    if let Ok(buffer) = editor.buffer_mut(id) {
                        buffer.highlight = None;
                    }
                    return;
                }
            },
        };

        let document = match document_for(documents, id, &profile, &text, version) {
            Ok(document) => document,
            Err(error) => {
                errors.insert(format!("{}:parse", profile.id), error.to_string());
                if let Ok(buffer) = editor.buffer_mut(id) {
                    buffer.highlight = None;
                }
                return;
            }
        };
        let tree = match tree_of(document) {
            Ok(tree) => tree,
            Err(error) => {
                errors.insert(format!("{}:parse", profile.id), error.to_string());
                if let Ok(buffer) = editor.buffer_mut(id) {
                    buffer.highlight = None;
                }
                return;
            }
        };
        match highlighter.runs(query, &profile, tree, &text, &editor.faces, Some(range)) {
            Ok(runs) => {
                errors.remove(&format!("{}:highlights", profile.id));
                if let Ok(buffer) = editor.buffer_mut(id) {
                    buffer.highlight = Some(HighlightLayer {
                        runs,
                        version,
                        covered: range,
                    });
                }
            }
            Err(error) => {
                errors.insert(format!("{}:highlights", profile.id), error.to_string());
                if let Ok(buffer) = editor.buffer_mut(id) {
                    buffer.highlight = None;
                }
            }
        }
    }
}

fn tree_of(document: &Document) -> Result<&Tree, LanguageError> {
    document
        .tree()
        .ok_or_else(|| LanguageError::new("document has no tree after parsing"))
}

fn document_for<'a>(
    documents: &'a mut HashMap<BufferId, Document>,
    id: BufferId,
    profile: &LanguageProfile,
    text: &str,
    version: u64,
) -> Result<&'a mut Document, LanguageError> {
    let needs_new = documents
        .get(&id)
        .is_none_or(|document| document.language_id() != profile.id);
    if needs_new {
        documents.insert(
            id,
            Document::new(profile.grammar.language(), profile.id.clone())?,
        );
    }
    let document = documents
        .get_mut(&id)
        .ok_or_else(|| LanguageError::new("document was not cached"))?;
    document.reparse(text, version)?;
    Ok(document)
}

/// Collect `ERROR` and `MISSING` nodes as diagnostics. Anonymous missing nodes
/// are only reachable through `is_missing`, so both kinds are checked.
fn collect_errors(node: Node<'_>, text: &str, diagnostics: &mut Vec<zako_core::Diagnostic>) {
    if node.is_error() || node.is_missing() {
        let start = char_of_byte(text, node.start_byte());
        let end = char_of_byte(text, node.end_byte()).max(CharPos::new(start.get() + 1));
        diagnostics.push(zako_core::Diagnostic {
            start,
            end,
            severity: 1,
            message: if node.is_missing() {
                format!("missing `{}`", node.kind())
            } else {
                "syntax error".to_string()
            },
            source: Some("tree-sitter".to_string()),
            code: None,
        });
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_errors(child, text, diagnostics);
    }
}

fn char_of_byte(text: &str, byte: usize) -> CharPos {
    CharPos::new(text[..byte.min(text.len())].chars().count())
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

#[cfg(test)]
mod tests {
    use super::*;
    use zako_core::Buffer;

    fn buffer(text: &str) -> Buffer {
        let mut buffer = Buffer::from_text("test.scm", text);
        buffer.language = Some("scheme".to_string());
        buffer
    }

    #[test]
    fn language_switch_rebuilds_the_document() {
        let mut state = LangState::new();
        let mut buffer = buffer("(a)");
        buffer.version = 1;
        let first = state
            .with_tree(zako_core::ids::buffer_from_u64(1), &buffer, |tree, _| {
                tree.root_node().kind().to_string()
            })
            .unwrap()
            .unwrap();
        assert_eq!(first, "program");

        buffer.language = Some("missing".to_string());
        assert!(
            state
                .with_tree(zako_core::ids::buffer_from_u64(1), &buffer, |_, _| ())
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn bad_query_is_recorded_in_health() {
        let mut state = LangState::new();
        let mut buffer = buffer("(a)");
        buffer.version = 1;
        let id = zako_core::ids::buffer_from_u64(2);
        let result = state.run_query(id, &buffer, "broken", Some("((list"), None);
        assert!(result.is_err());
        let error = result.unwrap_err();
        assert!(error.to_string().contains("query"));
    }

    #[test]
    fn switching_profiles_rebuilds_the_parser() {
        let mut state = LangState::new();
        let mut canary = zako_lang::scheme::profile();
        canary.id = "canary".to_string();
        canary
            .queries
            .insert("probe".to_string(), "(symbol) @symbol".to_string());
        state.register_language(canary).unwrap();

        let id = zako_core::ids::buffer_from_u64(3);
        let mut buffer = buffer("(a)");
        buffer.version = 1;
        assert!(
            state.run_query(id, &buffer, "probe", None, None).is_err(),
            "scheme has no probe query"
        );

        buffer.language = Some("canary".to_string());
        let matches = state
            .run_query(id, &buffer, "probe", None, None)
            .expect("canary query");
        assert!(!matches.is_empty());
    }
}
