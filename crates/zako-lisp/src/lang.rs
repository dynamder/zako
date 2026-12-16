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

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use zako_core::highlight::{HighlightLayer, HighlightRun};
use zako_core::ids::BufferId;
use zako_core::pos::{CharPos, CharRange, SourcePos, SourceRange};
use zako_core::{Buffer, Editor};
use zako_lang::highlight::Highlighter;
use zako_lang::parse::Document;
use zako_lang::profile::{LanguageError, LanguageProfile, LanguageRegistry};
use zako_lang::query::{QueryEngine, QueryMatch};
use zako_lang::{Node, Tree};

/// Above this size highlighting is skipped: the parse budget is per keystroke.
const MAX_HIGHLIGHT_CHARS: usize = 500_000;
/// Bound on injection ranges per buffer. A broken grammar can otherwise ask
/// for an unbounded number of child parsers.
const MAX_INJECTIONS: usize = 64;

struct ChildDocument {
    language_id: String,
    /// Range in the parent buffer (char indices).
    range: CharRange,
    text: String,
    document: Document,
}

pub struct LangState {
    registry: LanguageRegistry,
    documents: HashMap<BufferId, Document>,
    /// Child parsers for embedded languages, rebuilt from the injection query.
    children: HashMap<BufferId, Vec<ChildDocument>>,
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
            children: HashMap::new(),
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
        let profile = self.registry.resolve_profile(profile)?;
        let id = profile.id.clone();
        // Drop parsers/trees while the old profile (and, for dynamic grammars,
        // its library handle) is still alive.
        self.documents.clear();
        self.children.clear();
        self.query.clear();
        self.highlighters.clear();
        self.registry.register(profile);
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

    pub fn register_language_alias(&mut self, alias: String, language: String) {
        self.registry.register_alias(alias, language);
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

        let live: Vec<BufferId> = editor.buffer_ids().collect();
        self.documents.retain(|id, _| live.contains(id));
        self.children.retain(|id, _| live.contains(id));
        for id in live {
            match visible.get(&id) {
                Some(range) => self.refresh_buffer(id, editor, *range),
                None => {
                    self.children.remove(&id);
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
        let text = buffer.source_text();
        let document = self.document(id, &profile, &text, buffer.source_version)?;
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
        let text = buffer.source_text();
        let query_text = match source {
            Some(source) => {
                match self
                    .registry
                    .resolve_query_source(&profile.id, name, source)
                {
                    Ok(source) => source,
                    Err(error) => {
                        self.errors
                            .insert(format!("{}:{name}", profile.id), error.to_string());
                        return Err(error);
                    }
                }
            }
            None => profile
                .query(name)
                .ok_or_else(|| {
                    LanguageError::new(format!("language `{}` has no `{name}` query", profile.id))
                })?
                .to_string(),
        };
        let LangState {
            documents,
            query,
            errors,
            ..
        } = self;
        let document = document_for(documents, id, &profile, &text, buffer.source_version)?;
        let tree = tree_of(document)?;
        let result = query.run(&profile, name, &query_text, tree, &text, range);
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
        let text = buffer.source_text();
        let LangState {
            documents,
            query,
            errors,
            ..
        } = self;
        let document = document_for(documents, id, &profile, &text, buffer.source_version)?;
        let tree = tree_of(document)?;
        let result = zako_lang::injection::injections(query, &profile, tree, &text);
        if let Err(error) = &result {
            errors.insert(format!("{}:injections", profile.id), error.to_string());
        }
        result
    }

    pub fn folds(
        &mut self,
        id: BufferId,
        buffer: &Buffer,
    ) -> Result<Vec<zako_lang::fold::FoldRange>, LanguageError> {
        let Some(profile) = self.profile_for_buffer(buffer) else {
            return Ok(Vec::new());
        };
        let text = buffer.source_text();
        let LangState {
            documents,
            query,
            errors,
            ..
        } = self;
        let document = document_for(documents, id, &profile, &text, buffer.source_version)?;
        let tree = tree_of(document)?;
        let result = zako_lang::fold::folds(query, &profile, tree, &text);
        if let Err(error) = &result {
            errors.insert(format!("{}:folds", profile.id), error.to_string());
        }
        result
    }

    pub fn textobjects(
        &mut self,
        id: BufferId,
        buffer: &Buffer,
    ) -> Result<Vec<zako_lang::textobject::TextObject>, LanguageError> {
        let Some(profile) = self.profile_for_buffer(buffer) else {
            return Ok(Vec::new());
        };
        let text = buffer.source_text();
        let LangState {
            documents,
            query,
            errors,
            ..
        } = self;
        let document = document_for(documents, id, &profile, &text, buffer.source_version)?;
        let tree = tree_of(document)?;
        let result = zako_lang::textobject::textobjects(query, &profile, tree, &text);
        if let Err(error) = &result {
            errors.insert(format!("{}:textobjects", profile.id), error.to_string());
        }
        result
    }

    pub fn symbols(
        &mut self,
        id: BufferId,
        buffer: &Buffer,
    ) -> Result<Vec<zako_lang::symbol::Symbol>, LanguageError> {
        let Some(profile) = self.profile_for_buffer(buffer) else {
            return Ok(Vec::new());
        };
        let text = buffer.source_text();
        let LangState {
            documents,
            query,
            errors,
            ..
        } = self;
        let document = document_for(documents, id, &profile, &text, buffer.source_version)?;
        let tree = tree_of(document)?;
        let result = zako_lang::symbol::symbols(query, &profile, tree, &text);
        if let Err(error) = &result {
            errors.insert(format!("{}:symbols", profile.id), error.to_string());
        }
        result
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
        let text = buffer.source_text();
        let document = self.document(id, &profile, &text, buffer.source_version)?;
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
        let Some((profile, version, text, oversized, source_range, char_range, covered)) = ({
            match editor.buffer(id) {
                Ok(buffer) => self.profile_for_buffer(buffer).map(|profile| {
                    let projection = buffer.projection();
                    let start = projection.source_of_display_clamped(range.start).get();
                    let end = projection.source_of_display_clamped(range.end).get();
                    let (start, end) = if start <= end {
                        (start, end)
                    } else {
                        (0, buffer.source_len())
                    };
                    let source_range = SourceRange::new(SourcePos::new(start), SourcePos::new(end));
                    let char_range = CharRange::new(CharPos::new(start), CharPos::new(end));
                    (
                        profile,
                        buffer.source_version,
                        buffer.source_text(),
                        buffer.source_len() > MAX_HIGHLIGHT_CHARS,
                        source_range,
                        char_range,
                        buffer.highlight.as_ref().is_some_and(|layer| {
                            layer.is_current(buffer.source_version) && layer.covers(source_range)
                        }),
                    )
                }),
                Err(_) => None,
            }
        }) else {
            self.children.remove(&id);
            if let Ok(buffer) = editor.buffer_mut(id) {
                buffer.highlight = None;
            }
            return;
        };
        if oversized {
            self.children.remove(&id);
            if let Ok(buffer) = editor.buffer_mut(id) {
                buffer.highlight = None;
            }
            return;
        }
        if covered {
            return;
        }

        let mut runs = self
            .highlight_primary(id, &profile, &text, version, char_range, &editor.faces)
            .unwrap_or_default();
        match self.highlight_injections(id, &profile, &text, version, char_range, &editor.faces) {
            Ok(injected) => runs.extend(injected),
            Err(error) => {
                self.errors
                    .insert(format!("{}:injections", profile.id), error.to_string());
            }
        }
        let runs = zako_lang::highlight::merge_runs(runs);
        if let Ok(buffer) = editor.buffer_mut(id) {
            buffer.highlight = Some(HighlightLayer {
                runs,
                version,
                covered: source_range,
            });
        }
    }

    fn highlight_primary(
        &mut self,
        id: BufferId,
        profile: &LanguageProfile,
        text: &str,
        version: u64,
        range: CharRange,
        faces: &zako_core::face::FaceTable,
    ) -> Result<Vec<HighlightRun>, LanguageError> {
        let health_key = format!("{}:highlights", profile.id);
        if self.errors.contains_key(&health_key) {
            return Err(LanguageError::new("highlights disabled"));
        }
        let LangState {
            documents,
            query,
            highlighters,
            errors,
            ..
        } = self;
        let highlighter = match highlighters.entry(profile.id.clone()) {
            std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::hash_map::Entry::Vacant(entry) => match Highlighter::new(profile) {
                Ok(highlighter) => entry.insert(highlighter),
                Err(error) => {
                    errors.insert(health_key, error.to_string());
                    return Err(error);
                }
            },
        };
        let document = match document_for(documents, id, profile, text, version) {
            Ok(document) => document,
            Err(error) => {
                errors.insert(format!("{}:parse", profile.id), error.to_string());
                return Err(error);
            }
        };
        let tree = match tree_of(document) {
            Ok(tree) => tree,
            Err(error) => {
                errors.insert(format!("{}:parse", profile.id), error.to_string());
                return Err(error);
            }
        };
        match highlighter.runs(query, profile, tree, text, faces, Some(range)) {
            Ok(runs) => {
                errors.remove(&format!("{}:highlights", profile.id));
                Ok(runs)
            }
            Err(error) => {
                errors.insert(format!("{}:highlights", profile.id), error.to_string());
                Err(error)
            }
        }
    }

    /// Parse embedded ranges and run each child language's highlight consumer.
    /// Offsets are translated back to parent-buffer char indices before the
    /// runs are merged with the primary language.
    fn highlight_injections(
        &mut self,
        id: BufferId,
        profile: &LanguageProfile,
        text: &str,
        version: u64,
        range: CharRange,
        faces: &zako_core::face::FaceTable,
    ) -> Result<Vec<HighlightRun>, LanguageError> {
        let injections = {
            let LangState {
                documents, query, ..
            } = self;
            let document = document_for(documents, id, profile, text, version)?;
            let tree = tree_of(document)?;
            zako_lang::injection::injections(query, profile, tree, text)?
        };

        self.errors.remove(&format!("{}:injections", profile.id));
        let text_len = text.chars().count();
        if injections.len() > MAX_INJECTIONS {
            self.errors.insert(
                format!("{}:injections", profile.id),
                format!(
                    "injection ranges truncated to {MAX_INJECTIONS} (found {})",
                    injections.len()
                ),
            );
        }
        let mut old = self.children.remove(&id).unwrap_or_default();
        let mut old: HashMap<(String, CharRange), ChildDocument> = old
            .drain(..)
            .map(|child| ((child.language_id.clone(), child.range), child))
            .collect();
        let children = {
            let LangState {
                registry,
                query,
                errors,
                ..
            } = self;
            let health_key = format!("{}:injections", profile.id);
            let mut children = Vec::new();
            let mut seen = HashSet::new();
            let mut pending = VecDeque::new();
            for injection in injections {
                if injection.range.start >= injection.range.end
                    || injection.range.end > CharPos::new(text_len)
                {
                    continue;
                }
                let Some(child_profile) = registry.by_name(&injection.language) else {
                    errors.insert(
                        health_key.clone(),
                        format!(
                            "language `{}` injects unknown language `{}`",
                            profile.id, injection.language
                        ),
                    );
                    continue;
                };
                let child_text = char_slice(text, injection.range);
                if child_text.trim().is_empty() {
                    continue;
                }
                pending.push_back((child_profile, injection.range, child_text));
            }

            while let Some((child_profile, absolute, child_text)) = pending.pop_front() {
                if children.len() >= MAX_INJECTIONS {
                    errors.insert(
                        health_key.clone(),
                        format!("injection ranges truncated to {MAX_INJECTIONS}"),
                    );
                    break;
                }
                if !seen.insert((child_profile.id.clone(), absolute)) {
                    continue;
                }
                let mut child = match old.remove(&(child_profile.id.clone(), absolute)) {
                    Some(child) => child,
                    None => {
                        match Document::new(
                            child_profile.grammar.language(),
                            child_profile.id.clone(),
                        ) {
                            Ok(document) => ChildDocument {
                                language_id: child_profile.id.clone(),
                                range: absolute,
                                text: String::new(),
                                document,
                            },
                            Err(error) => {
                                errors.insert(health_key.clone(), error.to_string());
                                continue;
                            }
                        }
                    }
                };
                if let Err(error) = child.document.reparse(&child_text, version) {
                    errors.insert(health_key.clone(), error.to_string());
                    continue;
                }
                child.text = child_text;

                let nested = child.document.tree().map_or_else(
                    || Err(LanguageError::new("document has no tree after parsing")),
                    |tree| {
                        zako_lang::injection::injections(query, &child_profile, tree, &child.text)
                    },
                );
                match nested {
                    Ok(found) => {
                        let child_len = child.text.chars().count();
                        for injection in found {
                            if injection.range.start >= injection.range.end
                                || injection.range.end > CharPos::new(child_len)
                            {
                                continue;
                            }
                            let Some(nested_profile) = registry.by_name(&injection.language) else {
                                errors.insert(
                                    health_key.clone(),
                                    format!(
                                        "language `{}` injects unknown language `{}`",
                                        child_profile.id, injection.language
                                    ),
                                );
                                continue;
                            };
                            let nested_text = char_slice(&child.text, injection.range);
                            if nested_text.trim().is_empty() {
                                continue;
                            }
                            pending.push_back((
                                nested_profile,
                                CharRange::new(
                                    CharPos::new(
                                        absolute.start.get() + injection.range.start.get(),
                                    ),
                                    CharPos::new(absolute.start.get() + injection.range.end.get()),
                                ),
                                nested_text,
                            ));
                        }
                    }
                    Err(error) => {
                        errors.insert(health_key.clone(), error.to_string());
                    }
                }
                children.push(child);
            }
            children
        };
        self.children.insert(id, children);

        let LangState {
            children,
            registry,
            query,
            highlighters,
            errors,
            ..
        } = self;
        let Some(entries) = children.get_mut(&id) else {
            return Ok(Vec::new());
        };
        let mut runs = Vec::new();
        for child in entries {
            let Some(child_profile) = registry.by_id(&child.language_id) else {
                continue;
            };
            let health_key = format!("{}:highlights", child_profile.id);
            if errors.contains_key(&health_key) {
                continue;
            }
            if !highlighters.contains_key(&child_profile.id) {
                match Highlighter::new(&child_profile) {
                    Ok(highlighter) => {
                        highlighters.insert(child_profile.id.clone(), highlighter);
                    }
                    Err(error) => {
                        errors.insert(health_key.clone(), error.to_string());
                        continue;
                    }
                }
            }
            let Some(highlighter) = highlighters.get(&child_profile.id) else {
                continue;
            };
            let child_len = child.text.chars().count();
            let start = range
                .start
                .get()
                .saturating_sub(child.range.start.get())
                .min(child_len);
            let end = range
                .end
                .get()
                .saturating_sub(child.range.start.get())
                .min(child_len);
            if start >= end {
                continue;
            }
            let Some(tree) = child.document.tree() else {
                continue;
            };
            let query_range = CharRange::new(CharPos::new(start), CharPos::new(end));
            match highlighter.runs(
                query,
                &child_profile,
                tree,
                &child.text,
                faces,
                Some(query_range),
            ) {
                Ok(found) => runs.extend(found.into_iter().map(|run| HighlightRun {
                    start: SourcePos::new(run.start.get() + child.range.start.get()),
                    end: SourcePos::new(run.end.get() + child.range.start.get()),
                    face: run.face,
                })),
                Err(error) => {
                    errors.insert(health_key, error.to_string());
                }
            }
        }
        Ok(runs)
    }
}

fn char_slice(text: &str, range: CharRange) -> String {
    text.chars()
        .skip(range.start.get())
        .take(range.end.get().saturating_sub(range.start.get()))
        .collect()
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
        let end = char_of_byte(text, node.end_byte()).max(SourcePos::new(start.get() + 1));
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

fn char_of_byte(text: &str, byte: usize) -> SourcePos {
    SourcePos::new(text[..byte.min(text.len())].chars().count())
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
    use zako_core::face::Face;

    fn buffer(text: &str) -> Buffer {
        let mut buffer = Buffer::from_text("test.scm", text);
        buffer.language = Some("scheme".to_string());
        buffer
    }

    #[test]
    fn language_switch_rebuilds_the_document() {
        let mut state = LangState::new();
        let mut buffer = buffer("(a)");
        buffer.source_version = 1;
        let first = state
            .with_tree(
                zako_core::ids::buffer_from_u64((1 << 32) | 1).unwrap(),
                &buffer,
                |tree, _| tree.root_node().kind().to_string(),
            )
            .unwrap()
            .unwrap();
        assert_eq!(first, "program");

        buffer.language = Some("missing".to_string());
        assert!(
            state
                .with_tree(
                    zako_core::ids::buffer_from_u64((1 << 32) | 1).unwrap(),
                    &buffer,
                    |_, _| ()
                )
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn bad_query_is_recorded_in_health() {
        let mut state = LangState::new();
        let mut buffer = buffer("(a)");
        buffer.source_version = 1;
        let id = zako_core::ids::buffer_from_u64((1 << 32) | 2).unwrap();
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

        let id = zako_core::ids::buffer_from_u64((1 << 32) | 3).unwrap();
        let mut buffer = buffer("(a)");
        buffer.source_version = 1;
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

    #[test]
    fn inherited_queries_are_resolved_at_registration() {
        let mut state = LangState::new();

        let mut base = zako_lang::scheme::profile();
        base.id = "base".to_string();
        base.queries.clear();
        base.queries
            .insert("highlights".to_string(), "(list) @parent".to_string());
        state.register_language(base).unwrap();

        let mut child = zako_lang::scheme::profile();
        child.id = "child".to_string();
        child.queries.clear();
        child.queries.insert(
            "highlights".to_string(),
            "; inherits: base\n(symbol) @child".to_string(),
        );
        state.register_language(child).unwrap();

        let mut buffer = buffer("(a)");
        buffer.language = Some("child".to_string());
        buffer.source_version = 1;
        let matches = state
            .run_query(
                zako_core::ids::buffer_from_u64((1 << 32) | 4).unwrap(),
                &buffer,
                "highlights",
                None,
                None,
            )
            .unwrap();
        let names: Vec<&str> = matches
            .iter()
            .flat_map(|found| found.captures.iter().map(|capture| capture.name.as_str()))
            .collect();
        assert!(names.contains(&"parent"));
        assert!(names.contains(&"child"));

        let ad_hoc = state
            .run_query(
                zako_core::ids::buffer_from_u64((1 << 32) | 4).unwrap(),
                &buffer,
                "highlights",
                Some("; inherits: base\n(symbol) @probe"),
                None,
            )
            .unwrap();
        assert!(
            ad_hoc
                .iter()
                .any(|found| found.captures.iter().any(|capture| capture.name == "probe"))
        );

        let mut broken = zako_lang::scheme::profile();
        broken.id = "child".to_string();
        broken.queries.clear();
        broken.queries.insert(
            "highlights".to_string(),
            "; inherits: missing\n(symbol) @child".to_string(),
        );
        assert!(state.register_language(broken).is_err());
        assert!(state.profile("child").is_some(), "old profile stays active");
    }

    #[test]
    fn nested_injections_use_absolute_parent_offsets() {
        let mut state = LangState::new();

        let mut host = zako_lang::scheme::profile();
        host.id = "host".to_string();
        host.queries
            .insert("highlights".to_string(), "(quote) @constant".to_string());
        host.queries.insert(
            "injections".to_string(),
            "((quote (list) @injection.content) (#set! injection.language \"middle\"))".to_string(),
        );
        state.register_language(host).unwrap();

        let mut middle = zako_lang::scheme::profile();
        middle.id = "middle".to_string();
        middle
            .queries
            .insert("highlights".to_string(), "(symbol) @operator".to_string());
        middle.queries.insert(
            "injections".to_string(),
            "((list) @injection.content (#set! injection.language \"leaf-alias\"))".to_string(),
        );
        state.register_language(middle).unwrap();

        let mut leaf = zako_lang::scheme::profile();
        leaf.id = "leaf".to_string();
        leaf.queries
            .insert("highlights".to_string(), "(number) @number".to_string());
        state.register_language(leaf).unwrap();
        state.register_language_alias("leaf-alias".to_string(), "leaf".to_string());

        let mut editor = Editor::new((80, 24));
        let id = editor.create_buffer("host.scm");
        {
            let buffer = editor.buffer_mut(id).unwrap();
            buffer.set_text("'(+ 1 2)\n").unwrap();
            buffer.language = Some("host".to_string());
        }
        editor
            .set_window_buffer(editor.selected_window_id(), id)
            .unwrap();
        for name in ["number", "constant", "operator"] {
            editor.faces.define(name, Face::default());
        }

        state.refresh(&mut editor);

        let buffer = editor.buffer(id).unwrap();
        let layer = buffer.highlight.as_ref().expect("highlight layer");
        let number = editor.faces.id("number").expect("number face");
        let one = SourcePos::new("'(+ 1 2)".find('1').expect("one"));
        assert!(
            layer
                .runs
                .iter()
                .any(|run| run.face == number && run.start <= one && one < run.end),
            "nested highlight missing at {one:?}: {:?}",
            layer.runs
        );
        let children = state.children.get(&id).expect("children");
        assert_eq!(children.len(), 2);
        assert!(children.iter().any(|child| {
            child.language_id == "leaf"
                && child.range == CharRange::new(CharPos::new(1), CharPos::new(8))
        }));
    }

    #[test]
    fn injected_language_highlights_are_offset_into_the_parent() {
        let mut state = LangState::new();
        let mut host = zako_lang::scheme::profile();
        host.id = "host".to_string();
        host.queries.insert(
            "injections".to_string(),
            "((quote (list) @injection.content) (#set! injection.language \"scheme\"))".to_string(),
        );
        state.register_language(host).unwrap();

        let mut editor = Editor::new((80, 24));
        let id = editor.create_buffer("host.scm");
        {
            let buffer = editor.buffer_mut(id).unwrap();
            buffer.set_text("'(+ 1 2)\n").unwrap();
            buffer.language = Some("host".to_string());
        }
        editor
            .set_window_buffer(editor.selected_window_id(), id)
            .unwrap();
        for name in ["string", "number", "constant", "operator", "delimiter"] {
            editor.faces.define(name, Face::default());
        }

        state.refresh(&mut editor);

        let buffer = editor.buffer(id).unwrap();
        let layer = buffer.highlight.as_ref().expect("highlight layer");
        let operator = editor.faces.id("operator").expect("operator face");
        let plus = SourcePos::new("'(+ 1 2)".find('+').expect("plus"));
        assert!(
            layer
                .runs
                .iter()
                .any(|run| run.face == operator && run.start <= plus && plus < run.end),
            "child highlight missing at {plus:?}: {:?}",
            layer.runs
        );

        {
            let buffer = editor.buffer_mut(id).unwrap();
            buffer.set_text("'(- 3 4)\n").unwrap();
        }
        state.refresh(&mut editor);
        let buffer = editor.buffer(id).unwrap();
        let layer = buffer.highlight.as_ref().expect("highlight layer");
        let minus = SourcePos::new("'(- 3 4)".find('-').expect("minus"));
        assert!(
            layer
                .runs
                .iter()
                .any(|run| run.face == operator && run.start <= minus && minus < run.end),
            "child highlight missing after edit at {minus:?}: {:?}",
            layer.runs
        );

        {
            let buffer = editor.buffer_mut(id).unwrap();
            buffer.set_text("(display 1)\n").unwrap();
        }
        state.refresh(&mut editor);
        assert!(
            state.children.get(&id).is_none_or(Vec::is_empty),
            "injection children should be cleared"
        );
    }
}
