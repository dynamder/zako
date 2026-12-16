//! The extension object: session registry, event pumping and status.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use parking_lot::Mutex;
use serde_json::json;
use steel::steel_vm::engine::Engine;
use zako_core::ids::BufferId;
use zako_core::{BufferVisibility, Editor};
use zako_lisp::{Extension, Runtime};
use zako_lsp::Event;

use crate::native;
use crate::session::{Session, apply_diagnostics, path_to_uri, uri_to_path};
use crate::workspace_edit;

pub(crate) type SessionKey = (String, PathBuf);

#[derive(Clone, Debug)]
pub(crate) struct Binding {
    pub key: SessionKey,
    /// zako language id, so a buffer that switches languages can be detached.
    pub language_id: String,
    /// languageId sent to this server for this buffer.
    pub lsp_language_id: String,
}

pub(crate) struct LspState {
    sessions: Mutex<HashMap<SessionKey, Arc<Session>>>,
    bindings: Mutex<HashMap<BufferId, Vec<Binding>>>,
    status: Mutex<String>,
    /// Why the most recent session ended, kept until the next start/stop so
    /// `lsp-status` does not silently fall back to `off`.
    exit: Mutex<Option<String>>,
}

impl LspState {
    fn new() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            bindings: Mutex::new(HashMap::new()),
            status: Mutex::new("off".to_string()),
            exit: Mutex::new(None),
        }
    }

    pub(crate) fn session(&self, key: &SessionKey) -> Option<Arc<Session>> {
        self.sessions.lock().get(key).cloned()
    }

    pub(crate) fn session_for_buffer(&self, buffer: BufferId) -> Option<Arc<Session>> {
        let bindings = self.bindings.lock();
        let binding = bindings.get(&buffer)?.first()?;
        self.sessions.lock().get(&binding.key).cloned()
    }

    pub(crate) fn sessions(&self) -> Vec<Arc<Session>> {
        self.sessions.lock().values().cloned().collect()
    }

    pub(crate) fn register(
        &self,
        buffer: BufferId,
        language_id: String,
        lsp_language_id: String,
        session: Arc<Session>,
    ) {
        *self.exit.lock() = None;
        let key = (session.name.clone(), session.root.clone());
        self.sessions.lock().insert(key.clone(), session);
        let mut bindings = self.bindings.lock();
        let entries = bindings.entry(buffer).or_default();
        if !entries.iter().any(|binding| binding.key == key) {
            entries.push(Binding {
                key,
                language_id,
                lsp_language_id,
            });
        }
    }

    pub(crate) fn unbind(&self, buffer: BufferId, language_id: &str) {
        let mut bindings = self.bindings.lock();
        if let Some(entries) = bindings.get_mut(&buffer) {
            entries.retain(|binding| binding.language_id != language_id);
        }
    }

    pub(crate) fn remove_session(&self, key: &SessionKey) {
        self.sessions.lock().remove(key);
        let mut bindings = self.bindings.lock();
        for entries in bindings.values_mut() {
            entries.retain(|binding| &binding.key != key);
        }
    }

    pub(crate) fn set_status(&self, status: impl Into<String>) {
        *self.status.lock() = status.into();
    }

    pub(crate) fn set_exit(&self, message: impl Into<String>) {
        let message = message.into();
        *self.status.lock() = message.clone();
        *self.exit.lock() = Some(message);
    }

    pub(crate) fn status_text(&self) -> String {
        let live = self.sessions();
        let mut text = if live.is_empty() {
            self.exit
                .lock()
                .clone()
                .unwrap_or_else(|| self.status.lock().clone())
        } else {
            self.status.lock().clone()
        };
        for session in &live {
            for line in session.recent_logs() {
                text.push_str("\n  ");
                text.push_str(&line);
            }
        }
        text
    }

    pub(crate) fn stop_all(&self) {
        for session in self.sessions.lock().values() {
            session.close_documents();
        }
        self.sessions.lock().clear();
        self.bindings.lock().clear();
        *self.exit.lock() = None;
        self.set_status("off");
    }
}

pub struct LspExtension {
    state: Arc<LspState>,
    runtime: Mutex<Weak<Runtime>>,
}

impl Default for LspExtension {
    fn default() -> Self {
        Self::new()
    }
}

impl LspExtension {
    pub fn new() -> Self {
        Self {
            state: Arc::new(LspState::new()),
            runtime: Mutex::new(Weak::new()),
        }
    }
}

impl Extension for LspExtension {
    fn name(&self) -> &'static str {
        "lsp"
    }

    fn register(&self, engine: &mut Engine, runtime: Arc<Runtime>) {
        *self.runtime.lock() = Arc::downgrade(&runtime);
        native::register(engine, runtime, self.state.clone());
    }

    fn load(&self, engine: &mut Engine, core_dir: &Path) -> Result<(), String> {
        let path = core_dir.join("lsp.scm");
        if !path.is_file() {
            return Err(format!("missing {}", path.display()));
        }
        zako_lisp::engine::load_file(engine, &path)
    }

    fn poll(&self, editor: &mut Editor) {
        let sessions = self.state.sessions();
        if sessions.is_empty() {
            return;
        }
        let runtime = self.runtime.lock().upgrade();
        for session in &sessions {
            let (events, _logs, exited) = session.drain();
            for event in events {
                match event {
                    Event::Notification { method, params } => match method.as_str() {
                        "textDocument/publishDiagnostics" => apply_diagnostics(
                            editor,
                            &params,
                            session.capabilities.encoding,
                            &session.name,
                        ),
                        "window/showMessage" => {
                            if let Some(message) = params.get("message").and_then(|m| m.as_str()) {
                                editor.chrome.echo = Some(message.to_string());
                            }
                        }
                        _ => {}
                    },
                    Event::Request { id, method, params } => {
                        if method == "workspace/applyEdit" {
                            match workspace_edit::apply(
                                editor,
                                session.capabilities.encoding,
                                &session.root,
                                &params,
                            ) {
                                Ok(files) => {
                                    editor.chrome.echo =
                                        Some(format!("LSP: applied edit to {files} file(s)"));
                                    let _ = session.respond(&id, json!({ "applied": true }));
                                }
                                Err(reason) => {
                                    editor.chrome.echo =
                                        Some(format!("LSP: edit not applied: {reason}"));
                                    let _ = session.respond(
                                        &id,
                                        json!({ "applied": false, "failureReason": reason }),
                                    );
                                }
                            }
                        } else {
                            let _ = session.respond_error(&id, -32601, "method not found");
                        }
                    }
                    Event::Log(_) | Event::Exited(_) => {}
                }
            }
            if let Some(reason) = exited {
                let key = (session.name.clone(), session.root.clone());
                self.state.remove_session(&key);
                let mut message = format!("LSP: {} exited ({reason})", session.name);
                if let Some(line) = session.recent_logs().last() {
                    message.push_str(&format!("; last: {line}"));
                }
                editor.chrome.echo = Some(message.clone());
                self.state.set_exit(message);
                for (_, buffer) in editor.buffers_mut() {
                    if buffer.visibility != BufferVisibility::Shared {
                        continue;
                    }
                    buffer
                        .diagnostics
                        .retain(|diagnostic| diagnostic.source.as_deref() != Some(&session.name));
                }
            }
        }

        self.detach_stale_languages(editor, runtime.as_deref());
        self.close_vanished_documents(editor, &sessions);
        self.adopt_buffers(editor, runtime.as_deref());
        self.sync_buffers(editor, &sessions);

        let live = self.state.sessions();
        if let Some(session) = live.first() {
            self.state.set_status(format!(
                "{} ({})",
                session.name,
                session.capabilities.encoding.as_str()
            ));
        }
    }

    fn status(&self) -> Option<String> {
        Some(self.state.status_text())
    }
}

impl LspExtension {
    fn language_of(runtime: Option<&Runtime>, buffer: &zako_core::Buffer) -> Option<String> {
        runtime
            .and_then(|runtime| runtime.profile_for_buffer(buffer))
            .map(|profile| profile.id.clone())
            .or_else(|| buffer.language.clone())
    }

    /// Share a running session with other buffers of the same language. This
    /// is what makes one server serve every Scheme buffer, not just the buffer
    /// that ran `lsp-start`.
    fn adopt_buffers(&self, editor: &mut Editor, runtime: Option<&Runtime>) {
        let templates: HashMap<String, Vec<Binding>> =
            self.state.bindings.lock().values().flatten().fold(
                HashMap::new(),
                |mut map: HashMap<String, Vec<Binding>>, binding| {
                    map.entry(binding.language_id.clone())
                        .or_default()
                        .push(binding.clone());
                    map
                },
            );
        if templates.is_empty() {
            return;
        }
        let ids: Vec<BufferId> = editor.buffer_ids().collect();
        for id in ids {
            if self
                .state
                .bindings
                .lock()
                .get(&id)
                .is_some_and(|entries| !entries.is_empty())
            {
                continue;
            }
            let Ok(buffer) = editor.buffer(id) else {
                continue;
            };
            if buffer.visibility != BufferVisibility::Shared {
                continue;
            }
            let Some(language) = Self::language_of(runtime, buffer) else {
                continue;
            };
            let Some(templates) = templates.get(&language) else {
                continue;
            };
            for template in templates {
                if self.state.session(&template.key).is_some() {
                    self.state
                        .bindings
                        .lock()
                        .entry(id)
                        .or_default()
                        .push(template.clone());
                }
            }
        }
    }

    fn detach_stale_languages(&self, editor: &mut Editor, runtime: Option<&Runtime>) {
        let bindings = self.state.bindings.lock().clone();
        for (id, entries) in bindings {
            let buffer = editor.buffer(id).ok();
            let shared = buffer.is_some_and(|buffer| buffer.visibility == BufferVisibility::Shared);
            if !shared {
                let language = buffer.and_then(|buffer| Self::language_of(runtime, buffer));
                for binding in entries {
                    let stale = buffer.is_none()
                        || language.as_deref() != Some(binding.language_id.as_str());
                    if stale {
                        self.state.unbind(id, &binding.language_id);
                    }
                }
                continue;
            }
            let Some(buffer) = buffer else {
                continue;
            };
            let Some(language) = Self::language_of(runtime, buffer) else {
                continue;
            };
            for binding in entries {
                if binding.language_id != language {
                    self.state.unbind(id, &binding.language_id);
                    if let Some(session) = self.state.session(&binding.key)
                        && let Some(path) = buffer.file.as_ref()
                    {
                        session.queue_close(&path_to_uri(path));
                    }
                }
            }
        }
    }

    fn close_vanished_documents(&self, editor: &Editor, sessions: &[Arc<Session>]) {
        for session in sessions {
            for uri in session.open_uris() {
                let Some(path) = uri_to_path(&uri) else {
                    session.queue_close(&uri);
                    continue;
                };
                let open = editor.buffers().any(|(_, buffer)| {
                    buffer.visibility == BufferVisibility::Shared
                        && buffer.file.as_deref() == Some(path.as_path())
                });
                if !open {
                    session.queue_close(&uri);
                }
            }
        }
    }

    fn sync_buffers(&self, editor: &mut Editor, sessions: &[Arc<Session>]) {
        let bindings = self.state.bindings.lock().clone();
        let mut updates = Vec::new();
        for (id, entries) in bindings {
            let Ok(buffer) = editor.buffer(id) else {
                continue;
            };
            if buffer.visibility != BufferVisibility::Shared {
                continue;
            }
            let Some(path) = buffer.file.as_ref() else {
                continue;
            };
            let uri = path_to_uri(path);
            let version = buffer.source_version;
            let text = buffer.source_text();
            let modified = buffer.modified;
            updates.push((uri, version, text, modified, entries));
        }
        for (uri, version, text, modified, entries) in updates {
            for binding in entries {
                let Some(session) = sessions
                    .iter()
                    .find(|session| (session.name.clone(), session.root.clone()) == binding.key)
                else {
                    continue;
                };
                session.queue_update(&uri, &binding.lsp_language_id, version, || text.clone());
                if !modified {
                    session.queue_save(&uri, version, || text.clone());
                }
            }
        }
    }
}
