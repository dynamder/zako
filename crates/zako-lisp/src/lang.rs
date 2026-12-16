//! Per-buffer parsing, queries and highlighting.
//!
//! Owned by the owner thread (behind a mutex only because natives reach it
//! through `Arc<Runtime>`). Parsing happens under the editor lock for now; the
//! buffer text is small and `zako-lang` only reads a snapshot.
//!
//! Point queries on a large buffer parse a bounded window around the position
//! anchored to a safe top-level boundary instead of retaining a tree for the
//! whole file. Whole-buffer queries parse a transient tree whose peak memory
//! grows with the buffer, but it is not retained.
//!
//! Language policy lives in `LanguageProfile` values. This module only keeps
//! runtime state: registered profiles, one parser per buffer, compiled queries
//! and the highlight consumer. A language switch rebuilds the parser rather
//! than reusing a tree from another grammar.

mod window;

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use unicode_width::UnicodeWidthChar;
use window::{CachedWindow, choose_window, signature};
use zako_core::highlight::{HighlightLayer, HighlightRun};
use zako_core::ids::BufferId;
use zako_core::pos::{CharPos, CharRange, SourcePos, SourceRange};
use zako_core::{Buffer, Editor};
use zako_lang::Tree;
use zako_lang::highlight::Highlighter;
use zako_lang::parse::{Document, TreeSource};
use zako_lang::profile::{LanguageError, LanguageProfile, LanguageRegistry};
use zako_lang::query::{QueryEngine, QueryMatch};

/// Above this size highlighting is skipped: the parse budget is per keystroke.
const MAX_HIGHLIGHT_CHARS: usize = 500_000;
/// Buffers above this size parse a bounded window for point queries instead of
/// retaining a tree for the whole file.
const FULL_TREE_CHARS: usize = 1 << 18;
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

/// Source text handed to the parser, plus the slice of the buffer it covers.
struct ParsedText {
    text: String,
    window: CharRange,
    column_offset: usize,
}

pub struct LangState {
    registry: LanguageRegistry,
    documents: HashMap<BufferId, Document>,
    windows: HashMap<BufferId, CachedWindow>,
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
            windows: HashMap::new(),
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
        self.windows.clear();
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
        let tab_width = editor.options.tab_width;
        for (_, window) in editor.windows() {
            let Some(buffer) = editor.buffer(window.buffer()).ok() else {
                continue;
            };
            let range = visible_range(buffer, window, tab_width);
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
        self.windows.retain(|id, _| live.contains(id));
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
    ///
    /// `focus` is the source position a point query cares about. Buffers above
    /// [`FULL_TREE_CHARS`] are parsed around it so cost does not grow with the
    /// file; whole-buffer queries pass `None` and get the full text.
    pub fn with_tree<T>(
        &mut self,
        id: BufferId,
        buffer: &Buffer,
        focus: Option<CharPos>,
        tab_width: usize,
        f: impl FnOnce(&Tree, TreeSource<'_>) -> T,
    ) -> Result<Option<T>, LanguageError> {
        let Some(profile) = self.profile_for_buffer(buffer) else {
            return Ok(None);
        };
        let (window, text, column_offset) = match focus {
            Some(focus) => {
                let len = buffer.source_len();
                let focus = focus.min(CharPos::new(len));
                let required_end = CharPos::new((focus.get() + 1).min(len));
                let parsed =
                    self.source_for(id, buffer, &profile.id, focus, required_end, tab_width);
                (parsed.window, parsed.text, parsed.column_offset)
            }
            None => (
                CharRange::new(CharPos::ZERO, CharPos::new(buffer.source_len())),
                buffer.source_text(),
                0,
            ),
        };
        if focus.is_none() && window.len() > FULL_TREE_CHARS {
            self.documents.remove(&id);
            let mut document = Document::new(profile.grammar.language(), profile.id.clone())?;
            document.reparse_window(&text, window, buffer.source_version)?;
            let tree = tree_of(&document)?;
            return Ok(Some(f(
                tree,
                TreeSource::new(&text, window.start).with_column_offset(column_offset),
            )));
        }
        let document = document_for(
            &mut self.documents,
            id,
            &profile,
            &text,
            window,
            buffer.source_version,
        )?;
        let tree = tree_of(document)?;
        Ok(Some(f(
            tree,
            TreeSource::new(&text, window.start).with_column_offset(column_offset),
        )))
    }

    fn source_for(
        &mut self,
        id: BufferId,
        buffer: &Buffer,
        language_id: &str,
        focus: CharPos,
        required_end: CharPos,
        tab_width: usize,
    ) -> ParsedText {
        let len = buffer.source_len();
        let focus = focus.min(CharPos::new(len));
        let required_end = required_end.min(CharPos::new(len)).max(focus);
        if len <= FULL_TREE_CHARS {
            return ParsedText {
                text: buffer.source_text(),
                window: CharRange::new(CharPos::ZERO, CharPos::new(len)),
                column_offset: 0,
            };
        }
        if let Some(choice) = self.windows.get_mut(&id).and_then(|cache| {
            cache.try_reuse(
                buffer,
                language_id,
                buffer.source_version,
                focus,
                required_end,
                tab_width,
            )
        }) {
            return ParsedText {
                text: buffer.source_range_text(choice.range),
                window: choice.range,
                column_offset: choice.column_offset,
            };
        }
        let choice = choose_window(buffer, focus, required_end, tab_width);
        let text = buffer.source_range_text(choice.range);
        let start_signature = signature(&text);
        self.windows.insert(
            id,
            CachedWindow::new(
                language_id.to_string(),
                buffer.source_version,
                len,
                choice,
                start_signature,
            ),
        );
        ParsedText {
            text,
            window: choice.range,
            column_offset: choice.column_offset,
        }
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
        let result = with_full_document(
            documents,
            id,
            &profile,
            &text,
            buffer.source_version,
            |document| {
                let tree = tree_of(document)?;
                query.run(&profile, name, &query_text, tree, &text, range)
            },
        )?;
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
        let result = with_full_document(
            documents,
            id,
            &profile,
            &text,
            buffer.source_version,
            |document| {
                let tree = tree_of(document)?;
                zako_lang::injection::injections(query, &profile, tree, &text)
            },
        )?;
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
        let result = with_full_document(
            documents,
            id,
            &profile,
            &text,
            buffer.source_version,
            |document| {
                let tree = tree_of(document)?;
                zako_lang::fold::folds(query, &profile, tree, &text)
            },
        )?;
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
        let result = with_full_document(
            documents,
            id,
            &profile,
            &text,
            buffer.source_version,
            |document| {
                let tree = tree_of(document)?;
                zako_lang::textobject::textobjects(query, &profile, tree, &text)
            },
        )?;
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
        let result = with_full_document(
            documents,
            id,
            &profile,
            &text,
            buffer.source_version,
            |document| {
                let tree = tree_of(document)?;
                zako_lang::symbol::symbols(query, &profile, tree, &text)
            },
        )?;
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
        let LangState { documents, .. } = self;
        with_full_document(
            documents,
            id,
            &profile,
            &text,
            buffer.source_version,
            |document| {
                let tree = tree_of(document)?;
                Ok(zako_lang::sexp::syntax_errors(tree, &text))
            },
        )?
    }

    fn refresh_buffer(&mut self, id: BufferId, editor: &mut Editor, range: CharRange) {
        let Some((profile, version, source_len, source_range, char_range, covered)) = ({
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
                        buffer.source_len(),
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
        if source_len > MAX_HIGHLIGHT_CHARS {
            self.children.remove(&id);
            if let Ok(buffer) = editor.buffer_mut(id) {
                buffer.highlight = None;
            }
            return;
        }
        if covered {
            return;
        }

        let windowed = source_len > FULL_TREE_CHARS;
        let source = match editor.buffer(id) {
            Ok(buffer) if windowed => self.source_for(
                id,
                buffer,
                &profile.id,
                char_range.start,
                char_range.end,
                editor.options.tab_width,
            ),
            Ok(buffer) => ParsedText {
                text: buffer.source_text(),
                window: CharRange::new(CharPos::ZERO, CharPos::new(source_len)),
                column_offset: 0,
            },
            Err(_) => {
                self.children.remove(&id);
                return;
            }
        };
        let window_len = source.window.len();
        let local_start = char_range
            .start
            .get()
            .saturating_sub(source.window.start.get())
            .min(window_len);
        let local_end = char_range
            .end
            .get()
            .saturating_sub(source.window.start.get())
            .min(window_len)
            .max(local_start);
        let local = CharRange::new(CharPos::new(local_start), CharPos::new(local_end));
        let covered_range = if windowed {
            SourceRange::new(
                SourcePos::new(source.window.start.get() + local.start.get()),
                SourcePos::new(source.window.start.get() + local.end.get()),
            )
        } else {
            source_range
        };
        let mut runs =
            match self.highlight_primary(id, &profile, &source, version, local, &editor.faces) {
                Ok(runs) if windowed => rebase_runs(runs, source.window.start),
                Ok(runs) => runs,
                Err(_) => Vec::new(),
            };
        if windowed {
            self.children.remove(&id);
        } else {
            match self.highlight_injections(
                id,
                &profile,
                &source.text,
                version,
                local,
                &editor.faces,
            ) {
                Ok(injected) => runs.extend(injected),
                Err(error) => {
                    self.errors
                        .insert(format!("{}:injections", profile.id), error.to_string());
                }
            }
        }
        let runs = zako_lang::highlight::merge_runs(runs);
        if let Ok(buffer) = editor.buffer_mut(id) {
            buffer.highlight = Some(HighlightLayer {
                runs,
                version,
                covered: covered_range,
            });
        }
    }

    fn highlight_primary(
        &mut self,
        id: BufferId,
        profile: &LanguageProfile,
        source: &ParsedText,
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
        let document =
            match document_for(documents, id, profile, &source.text, source.window, version) {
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
        match highlighter.runs(query, profile, tree, &source.text, faces, Some(range)) {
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
            let window = CharRange::new(CharPos::ZERO, CharPos::new(text.chars().count()));
            let document = document_for(documents, id, profile, text, window, version)?;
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
    window: CharRange,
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
    document.reparse_window(text, window, version)?;
    Ok(document)
}

/// Run `f` on a document for the whole `text`.
///
/// A full tree above [`FULL_TREE_CHARS`] is parsed without being retained: it
/// would grow with the file and the next point query would replace it anyway.
/// Its peak memory still scales with `text` for the duration of the parse.
fn with_full_document<T>(
    documents: &mut HashMap<BufferId, Document>,
    id: BufferId,
    profile: &LanguageProfile,
    text: &str,
    version: u64,
    f: impl FnOnce(&Document) -> T,
) -> Result<T, LanguageError> {
    let len = text.chars().count();
    let window = CharRange::new(CharPos::ZERO, CharPos::new(len));
    if len > FULL_TREE_CHARS {
        documents.remove(&id);
        let mut document = Document::new(profile.grammar.language(), profile.id.clone())?;
        document.reparse_window(text, window, version)?;
        return Ok(f(&document));
    }
    let document = document_for(documents, id, profile, text, window, version)?;
    Ok(f(document))
}

fn rebase_runs(runs: Vec<HighlightRun>, base: CharPos) -> Vec<HighlightRun> {
    runs.into_iter()
        .map(|run| HighlightRun {
            start: SourcePos::new(run.start.get() + base.get()),
            end: SourcePos::new(run.end.get() + base.get()),
            face: run.face,
        })
        .collect()
}

/// Char range of the visible lines and columns, plus one line of margin so
/// scrolling by a line does not always trigger a re-query.
fn visible_range(buffer: &Buffer, window: &zako_core::Window, tab_width: usize) -> CharRange {
    let start_line = buffer.char_line(window.start());
    let rows = window.text_rows() + 1;
    let end_line = (start_line + rows).min(buffer.line_count().saturating_sub(1));
    let hscroll = window.hscroll().get();
    let width = window.rect().w as usize;
    let (from, _) = visible_line_bounds(buffer, start_line, hscroll, width, tab_width);
    let (_, to) = visible_line_bounds(buffer, end_line, hscroll, width, tab_width);
    CharRange::new(from, to.max(from))
}

fn visible_line_bounds(
    buffer: &Buffer,
    line: usize,
    hscroll: usize,
    width: usize,
    tab_width: usize,
) -> (CharPos, CharPos) {
    let (start, end) = buffer.line_bounds(line);
    if start >= end || width == 0 {
        return (start, end);
    }
    if end.get() - start.get() > 8192 {
        let margin = width.saturating_mul(2).max(512);
        let point = buffer.point().get();
        if point >= start.get() && point <= end.get() {
            let from = point.saturating_sub(margin).max(start.get());
            let to = point.saturating_add(margin).min(end.get());
            return (CharPos::new(from), CharPos::new(to));
        }
        let from = start
            .get()
            .saturating_add(hscroll.saturating_sub(margin))
            .min(end.get())
            .max(start.get());
        let to = start
            .get()
            .saturating_add(hscroll)
            .saturating_add(width)
            .saturating_add(margin)
            .min(end.get())
            .max(from);
        return (CharPos::new(from), CharPos::new(to));
    }
    let tab_width = tab_width.max(1);
    let mut column = 0usize;
    let mut visible_start = None;
    let mut visible_end = start;
    let mut position = start.get();
    for ch in buffer.rope().slice(start.get()..end.get()).chars() {
        let advance = if ch == '\t' {
            tab_width - (column % tab_width)
        } else {
            UnicodeWidthChar::width(ch).unwrap_or(0)
        };
        let char_pos = position;
        position += 1;
        if column + advance <= hscroll {
            column += advance;
            continue;
        }
        if column < hscroll {
            column += advance;
            continue;
        }
        if column + advance > hscroll + width {
            break;
        }
        if visible_start.is_none() {
            visible_start = Some(CharPos::new(char_pos));
        }
        visible_end = CharPos::new(position);
        column += advance;
    }
    match visible_start {
        Some(start) => (start, visible_end),
        None if hscroll == 0 => (start, end),
        None => (CharPos::new(end.get()), CharPos::new(end.get())),
    }
}

#[cfg(test)]
mod tests {
    use super::window::TREE_WINDOW_CHARS;
    use super::*;
    use zako_core::Buffer;
    use zako_core::face::Face;

    fn buffer(text: &str) -> Buffer {
        let mut buffer = Buffer::from_text("test.scm", text);
        buffer.language = Some("scheme".to_string());
        buffer
    }

    fn point_window(buffer: &Buffer, focus: usize) -> ParsedText {
        let mut state = LangState::new();
        let required_end = CharPos::new((focus + 1).min(buffer.source_len()));
        state.source_for(
            zako_core::ids::buffer_from_u64((1 << 32) | 1).unwrap(),
            buffer,
            "scheme",
            CharPos::new(focus),
            required_end,
            8,
        )
    }

    #[test]
    fn small_buffers_keep_the_whole_tree() {
        let buffer = buffer("(define x 1)\n");
        let parsed = point_window(&buffer, 5);
        assert_eq!(parsed.window.start, CharPos::ZERO);
        assert_eq!(parsed.window.end, CharPos::new(buffer.source_len()));
        assert_eq!(parsed.text, buffer.source_text());
    }

    #[test]
    fn large_buffers_parse_a_bounded_window_around_the_focus() {
        let unit = "(define (f x) (+ x 1))\n";
        let buffer = buffer(&unit.repeat(20_000));
        let focus = buffer.source_len() / 2 + 5;
        let parsed = point_window(&buffer, focus);
        let window = parsed.window;
        let text = parsed.text;
        assert!(window.start < CharPos::new(focus));
        assert!(window.end > CharPos::new(focus));
        assert!(window.len() <= TREE_WINDOW_CHARS);
        assert_eq!(text.chars().count(), window.len());
        assert!(
            text.starts_with(unit),
            "window does not start at a top-level form: {:?}",
            text.chars().take(20).collect::<String>()
        );
        assert_eq!(buffer.source_range_text(window), text);
    }

    fn large_literal_buffer(open: &str, filler: &str, close: &str) -> Buffer {
        const TOTAL_CHARS: usize = 321_006;
        const FOCUS: usize = 20_000;
        let unit = "(define (f x) (+ x 1))\n";
        let mut text = String::new();
        while text.chars().count() < 3_000 {
            text.push_str(unit);
        }
        text.push_str(open);
        text.push('\n');
        while text.chars().count() < 31_000 {
            text.push_str(filler);
            text.push('\n');
        }
        text.push_str(close);
        text.push('\n');
        while text.chars().count() + unit.chars().count() <= TOTAL_CHARS {
            text.push_str(unit);
        }
        while text.chars().count() < TOTAL_CHARS {
            text.push(' ');
        }
        assert_eq!(text.chars().count(), TOTAL_CHARS);
        assert!(FOCUS > open.len() + 3_000);
        buffer(&text)
    }

    #[test]
    fn large_buffer_block_comment_anchor_stays_outside_the_comment() {
        let buffer = large_literal_buffer("#|", "(commented form here)", "|#");
        let focus = CharPos::new(20_000);
        let state = LangState::new()
            .with_tree(
                zako_core::ids::buffer_from_u64((1 << 32) | 10).unwrap(),
                &buffer,
                Some(focus),
                8,
                |tree, source| {
                    let local = source.to_local(focus);
                    (
                        zako_lang::sexp::parse_state(tree, source.text(), local).in_comment,
                        zako_lang::nav::kind_at(tree, source.text(), local).unwrap_or_default(),
                    )
                },
            )
            .unwrap()
            .unwrap();
        assert!(
            state.0,
            "focus inside a block comment must report in_comment"
        );
        assert_eq!(state.1, "block_comment");
    }

    #[test]
    fn large_buffer_string_anchor_stays_outside_the_string() {
        let buffer = large_literal_buffer("\"", "(commented form here)", "\"");
        let focus = CharPos::new(20_000);
        let state = LangState::new()
            .with_tree(
                zako_core::ids::buffer_from_u64((1 << 32) | 11).unwrap(),
                &buffer,
                Some(focus),
                8,
                |tree, source| {
                    let local = source.to_local(focus);
                    let state = zako_lang::sexp::parse_state(tree, source.text(), local);
                    (
                        state.in_string,
                        zako_lang::nav::kind_at(tree, source.text(), local).unwrap_or_default(),
                    )
                },
            )
            .unwrap()
            .unwrap();
        assert!(state.0, "focus inside a string must report in_string");
        assert_eq!(state.1, "string");
    }

    #[test]
    fn large_buffer_quoted_form_anchor_includes_the_prefix() {
        let unit = "'(define (f x) (+ x 1))\n";
        let buffer = buffer(&unit.repeat(20_000));
        let focus = buffer.source_len() / 2 + 5;
        let parsed = point_window(&buffer, focus);
        assert!(parsed.window.start < CharPos::new(focus));
        assert!(parsed.window.end > CharPos::new(focus));
        assert!(parsed.window.len() <= TREE_WINDOW_CHARS);
        assert!(parsed.text.starts_with(unit));
    }

    #[test]
    fn large_form_windows_stay_bounded_and_clip_the_form() {
        let body = "  (define (f x) (+ x 1))\n".repeat(20_000);
        let text = format!("(begin\n{body})\n");
        let buffer = buffer(&text);
        let focus = buffer.source_len() / 2;
        let parsed = point_window(&buffer, focus);
        let window = parsed.window;
        assert!(window.start < CharPos::new(focus));
        assert!(window.end > CharPos::new(focus));
        assert!(window.len() <= TREE_WINDOW_CHARS);
        assert!(window.start > CharPos::ZERO);
        assert!(!parsed.text.starts_with("(begin"));
    }

    #[test]
    fn windowed_refresh_skips_injection_children() {
        let mut state = LangState::new();
        let mut host = zako_lang::scheme::profile();
        host.id = "host".to_string();
        host.queries
            .insert("highlights".to_string(), "(number) @number".to_string());
        host.queries.insert(
            "injections".to_string(),
            "((quote (list) @injection.content) (#set! injection.language \"scheme\"))".to_string(),
        );
        state.register_language(host).unwrap();

        let mut editor = Editor::new((80, 24));
        let id = editor.create_buffer("large-host.scm");
        {
            let buffer = editor.buffer_mut(id).unwrap();
            let mut text = String::from("'(+ 1 2)\n");
            while text.chars().count() <= FULL_TREE_CHARS {
                text.push_str("(display 1)\n");
            }
            buffer.set_text(&text);
            buffer.language = Some("host".to_string());
        }
        editor
            .set_window_buffer(editor.selected_window_id(), id)
            .unwrap();
        editor.faces.define("number", Face::default());

        state.refresh(&mut editor);

        assert!(
            state.children.get(&id).is_none_or(Vec::is_empty),
            "windowed refresh must skip injections"
        );
        assert!(editor.buffer(id).unwrap().highlight.is_some());
    }

    #[test]
    fn full_tree_threshold_counts_chars_not_bytes() {
        let text = "; 中\n".repeat(50_000);
        assert_eq!(text.chars().count(), 200_000);
        assert!(text.len() > FULL_TREE_CHARS);
        let mut buffer = buffer(&text);
        buffer.source_version = 1;
        let id = zako_core::ids::buffer_from_u64((1 << 32) | 12).unwrap();
        let mut state = LangState::new();
        state.with_tree(id, &buffer, None, 8, |_, _| ()).unwrap();
        assert!(
            state.documents.contains_key(&id),
            "buffer under FULL_TREE_CHARS (chars) must keep its tree"
        );
        state
            .run_query(id, &buffer, "highlights", None, None)
            .unwrap();
        assert!(
            state.documents.contains_key(&id),
            "whole-buffer query under FULL_TREE_CHARS (chars) must keep its tree"
        );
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
                None,
                8,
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
                    None,
                    8,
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

    #[derive(Debug, PartialEq)]
    struct Snapshot {
        state: zako_lang::sexp::ParseState,
        kind: String,
        range: Option<zako_lang::nav::NodeRange>,
        defun: Option<(CharPos, CharPos)>,
        matching: Option<CharPos>,
        scan: Option<CharPos>,
        indent: zako_lang::indent::IndentContext,
    }

    fn snapshot(state: &mut LangState, id: BufferId, buffer: &Buffer, focus: CharPos) -> Snapshot {
        state
            .with_tree(id, buffer, Some(focus), 8, |tree, source| {
                let local = source.to_local(focus);
                let mut parse = zako_lang::sexp::parse_state(tree, source.text(), local);
                parse.open = parse.open.map(|position| source.to_source(position));
                parse.first_arg = parse.first_arg.map(|position| source.to_source(position));
                let defun = zako_lang::sexp::defun_bounds(tree, source.text(), local)
                    .map(|(start, end)| (source.to_source(start), source.to_source(end)));
                let matching = zako_lang::sexp::matching_paren(tree, source.text(), local)
                    .map(|position| source.to_source(position));
                let scan = zako_lang::sexp::scan_sexps(tree, source.text(), local, 1)
                    .map(|position| source.to_source(position));
                let range = zako_lang::nav::node_at(tree, source.text(), local).map(|range| {
                    zako_lang::nav::NodeRange {
                        start: source.to_source(range.start),
                        end: source.to_source(range.end),
                    }
                });
                Snapshot {
                    state: parse,
                    kind: zako_lang::nav::kind_at(tree, source.text(), local).unwrap_or_default(),
                    range,
                    defun,
                    matching,
                    scan,
                    indent: zako_lang::indent::context_with_column_offset(
                        tree,
                        source.text(),
                        local,
                        8,
                        source.column_offset(),
                    ),
                }
            })
            .unwrap()
            .unwrap()
    }

    fn shifted(position: CharPos, offset: usize) -> CharPos {
        CharPos::new(position.get() + offset)
    }

    fn assert_shifted_snapshot(small: &Snapshot, large: &Snapshot, offset: usize) {
        assert_eq!(small.state.depth, large.state.depth);
        assert_eq!(small.state.in_string, large.state.in_string);
        assert_eq!(small.state.in_comment, large.state.in_comment);
        assert_eq!(small.state.arg_index, large.state.arg_index);
        assert_eq!(
            small.state.open.map(|p| shifted(p, offset)),
            large.state.open
        );
        assert_eq!(
            small.state.first_arg.map(|p| shifted(p, offset)),
            large.state.first_arg
        );
        assert_eq!(small.state.head, large.state.head);
        assert_eq!(small.state.head_is_list, large.state.head_is_list);
        assert_eq!(small.kind, large.kind);
        assert_eq!(
            small.range.map(|range| zako_lang::nav::NodeRange {
                start: shifted(range.start, offset),
                end: shifted(range.end, offset),
            }),
            large.range
        );
        assert_eq!(
            small
                .defun
                .map(|(start, end)| (shifted(start, offset), shifted(end, offset))),
            large.defun
        );
        assert_eq!(small.matching.map(|p| shifted(p, offset)), large.matching);
        assert_eq!(small.scan.map(|p| shifted(p, offset)), large.scan);
        assert_eq!(small.indent, large.indent);
    }

    fn compare_large_window(small_text: &str, pad: &str, trap: &str, local_focus: usize) {
        let large_text = format!("{pad}{trap}{small_text}");
        let offset = pad.chars().count() + trap.chars().count();
        let small_buffer = buffer(small_text);
        let large_buffer = buffer(&large_text);
        let small = snapshot(
            &mut LangState::new(),
            zako_core::ids::buffer_from_u64((1 << 32) | 20).unwrap(),
            &small_buffer,
            CharPos::new(local_focus),
        );
        let large = snapshot(
            &mut LangState::new(),
            zako_core::ids::buffer_from_u64((1 << 32) | 21).unwrap(),
            &large_buffer,
            CharPos::new(offset + local_focus),
        );
        assert_shifted_snapshot(&small, &large, offset);
    }

    #[test]
    fn window_covers_a_small_top_level_form_past_256k() {
        let mut target = String::from("(begin\n");
        for index in 0..2000 {
            target.push_str(&format!("  a{index}\n"));
        }
        target.push_str("  end)\n");
        let pad = "(define (pad i) i)\n".repeat(14_000);
        let large_text = format!("{pad}{target}");
        let offset = pad.chars().count();
        let small_buffer = buffer(&target);
        let large_buffer = buffer(&large_text);
        for local in [0usize, 100] {
            let small = snapshot(
                &mut LangState::new(),
                zako_core::ids::buffer_from_u64((1 << 32) | 30).unwrap(),
                &small_buffer,
                CharPos::new(local),
            );
            let large = snapshot(
                &mut LangState::new(),
                zako_core::ids::buffer_from_u64((1 << 32) | 31).unwrap(),
                &large_buffer,
                CharPos::new(offset + local),
            );
            assert_eq!(small.state.depth, 1);
            assert_eq!(large.state.depth, 1);
            if local == 100 {
                assert_eq!(large.state.head.as_deref(), Some("begin"));
            }
            assert_eq!(large.kind, "list");
            assert_shifted_snapshot(&small, &large, offset);
        }
    }

    #[test]
    fn window_scanner_matches_grammar_on_tricky_prefixes() {
        let mut lines = vec!["(define (target x)".to_string(), "  (list)".to_string()];
        for index in 0..1250 {
            lines.push(format!("    a{index}"));
        }
        lines.push("    x))".to_string());
        let target = lines.join("\n") + "\n";
        let local_focus = target.find("a1200").unwrap();
        let filler = "(define (g x) (+ x 1))\n".repeat(600);
        let pad = "(define (pad i) i)\n".repeat(14_211);
        let prefix = format!("{pad}{filler}");
        for trap in [
            "(trap ;c\r)\n",
            "(trap ;c\u{2028})\n",
            "(trap ;c\u{85})\n",
            "(trap ;c\u{2029})\n",
            "(trap sym\\x3b;x)\n",
            "(trap #;#'(a) 1)\n",
            "(trap #;#vu8(1 2))\n",
        ] {
            compare_large_window(&target, &prefix, trap, local_focus);
        }
    }

    #[test]
    fn window_scanner_recognizes_byte_vector_and_datum_label_prefixes() {
        let pad = "(define (pad i) i)\n".repeat(15_000);
        let numbers: Vec<String> = (0..3000).map(|index| (index % 256).to_string()).collect();
        let byte_vector = format!("#vu8({})\n", numbers.join(" "));
        let local_focus = byte_vector[10..]
            .find(|ch: char| ch.is_ascii_digit())
            .map(|offset| 10 + offset)
            .unwrap();
        for focus in [local_focus, 0] {
            compare_large_window(&byte_vector, &pad, "", focus);
        }

        let label = format!("#1=({})\n", "(a b) ".repeat(2400));
        let label_focus = label.rfind("(a b)").unwrap();
        for focus in [label_focus, 0] {
            compare_large_window(&label, &pad, "", focus);
        }
    }

    #[test]
    fn window_indent_keeps_the_source_line_column() {
        let pad = "(define (pad i) i)\n".repeat(14_000);
        let mut lines = vec!["  (begin".to_string()];
        for index in 0..1400 {
            lines.push(format!("    a{index}"));
        }
        lines.push("    end)".to_string());
        let plain = lines.join("\n") + "\n";
        let plain_focus = plain.find("a1200").unwrap();
        let inline = format!("  (a) (begin\n{}\n", {
            let mut rest = lines[1..].join("\n");
            rest.push('\n');
            rest
        });
        let inline_focus = inline.find("a1200").unwrap();
        for (text, focus, column) in [(plain, plain_focus, 2usize), (inline, inline_focus, 6usize)]
        {
            let large_text = format!("{pad}{text}");
            let offset = pad.chars().count();
            let small_buffer = buffer(&text);
            let large_buffer = buffer(&large_text);
            let small = snapshot(
                &mut LangState::new(),
                zako_core::ids::buffer_from_u64((1 << 32) | 40).unwrap(),
                &small_buffer,
                CharPos::new(focus),
            );
            let large = snapshot(
                &mut LangState::new(),
                zako_core::ids::buffer_from_u64((1 << 32) | 41).unwrap(),
                &large_buffer,
                CharPos::new(offset + focus),
            );
            assert_eq!(small.indent.open_column, Some(column));
            assert_eq!(large.indent.open_column, Some(column));
            assert_shifted_snapshot(&small, &large, offset);
        }
    }

    #[test]
    fn deep_datum_comment_chain_falls_back_to_a_bounded_window() {
        let mut valid = "#;".repeat(70_000);
        valid.push_str(&"a ".repeat(70_000));
        valid.push_str("(define (f) 1)\n");
        let mut bare = "#;".repeat(140_000);
        bare.push_str("(define (f) 1)\n");
        for text in [valid, bare] {
            let text_buffer = buffer(&text);
            let focus = CharPos::new(text.chars().count());
            let mut state = LangState::new();
            let id = zako_core::ids::buffer_from_u64((1 << 32) | 50).unwrap();
            let length = state
                .with_tree(id, &text_buffer, Some(focus), 8, |_, source| {
                    source.text().chars().count()
                })
                .unwrap()
                .unwrap();
            assert!(length <= super::window::TREE_WINDOW_HARD_CHARS);
            assert!(
                state.documents[&id].text().chars().count()
                    <= super::window::TREE_WINDOW_HARD_CHARS
            );
        }
    }

    #[test]
    fn single_line_and_long_literal_windows_stay_bounded() {
        let mut single = String::from("(begin ");
        single.push_str(&"a ".repeat(150_000));
        single.push(')');
        let single_buffer = buffer(&single);
        let mut state = LangState::new();
        let id = zako_core::ids::buffer_from_u64((1 << 32) | 60).unwrap();
        let focus = CharPos::new(single.chars().count() - 2);
        state
            .with_tree(id, &single_buffer, Some(focus), 8, |_, _| ())
            .unwrap();
        assert!(
            state.documents[&id].text().chars().count() <= super::window::TREE_WINDOW_HARD_CHARS
        );
        let parsed = point_window(&single_buffer, focus.get());
        assert!(parsed.text.chars().count() <= 2048);

        let comment = format!("(a\n#|{}|#\n(b)\n", "x ".repeat(150_000));
        let comment_buffer = buffer(&comment);
        let mut state = LangState::new();
        let id = zako_core::ids::buffer_from_u64((1 << 32) | 61).unwrap();
        state
            .with_tree(
                id,
                &comment_buffer,
                Some(CharPos::new(comment.chars().count() / 2)),
                8,
                |_, _| (),
            )
            .unwrap();
        assert!(
            state.documents[&id].text().chars().count() <= super::window::TREE_WINDOW_HARD_CHARS
        );
    }

    #[test]
    fn single_line_highlight_stays_within_the_viewport() {
        let mut editor = Editor::new((80, 24));
        let id = editor.create_buffer("single-line-highlight.scm");
        {
            let buffer = editor.buffer_mut(id).unwrap();
            let mut text = String::from("(begin ");
            text.push_str(&"a ".repeat(150_000));
            text.push(')');
            buffer.set_text(&text);
            buffer.language = Some("scheme".to_string());
            buffer.set_point(CharPos::new(text.chars().count() - 10));
        }
        editor
            .set_window_buffer(editor.selected_window_id(), id)
            .unwrap();
        {
            let window = editor.window_mut(editor.selected_window_id()).unwrap();
            window.set_hscroll(zako_core::pos::CellPos::new(299_900));
        }
        let buffer = editor.buffer(id).unwrap();
        let window = editor.window(editor.selected_window_id()).unwrap();
        let range = visible_range(buffer, window, 8);
        assert!(range.len() <= 1024, "visible range was {}", range.len());
        assert!(range.start.get() > 299_000);

        let mut state = LangState::new();
        state.refresh(&mut editor);
        let buffer = editor.buffer(id).unwrap();
        let layer = buffer.highlight.as_ref().expect("highlight layer");
        let covered = layer.covered.end.get() - layer.covered.start.get();
        assert!(covered <= 2048, "highlight covered {covered} chars");
        assert!(
            state.documents[&id].text().chars().count() <= super::window::TREE_WINDOW_HARD_CHARS
        );
    }
}
