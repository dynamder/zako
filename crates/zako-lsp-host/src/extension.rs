//! The extension object: session registry, event pumping and status.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};
use serde_json::json;
use steel::steel_vm::engine::Engine;
use zako_core::ids::BufferId;
use zako_core::{BufferVisibility, Editor};
use zako_lang::profile::ServerSpec;
use zako_lisp::{Extension, Runtime};
use zako_lsp::Event;

use crate::native::{self, fallback_server, workspace_root};
use crate::session::{Session, apply_diagnostics, path_to_uri, same_file, uri_to_path};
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

#[derive(Clone)]
struct AutoStartCompletion {
    buffer: BufferId,
    profile_id: String,
    lsp_language_id: String,
    key: SessionKey,
    server: String,
    result: Result<(), String>,
}

#[derive(Default)]
struct StartState {
    attempted: HashSet<SessionKey>,
    starting: HashSet<SessionKey>,
    completions: Vec<AutoStartCompletion>,
    epoch: u64,
}

pub(crate) struct LspState {
    sessions: Mutex<HashMap<SessionKey, Arc<Session>>>,
    bindings: Mutex<HashMap<BufferId, Vec<Binding>>>,
    status: Mutex<String>,
    /// Why the most recent session ended, kept until the next start/stop so
    /// `lsp-status` does not silently fall back to `off`.
    exit: Mutex<Option<String>>,
    start: Mutex<StartState>,
    start_cond: Condvar,
    auto_start: AtomicBool,
}

impl LspState {
    fn new() -> Self {
        Self {
            sessions: Mutex::new(HashMap::new()),
            bindings: Mutex::new(HashMap::new()),
            status: Mutex::new("off".to_string()),
            exit: Mutex::new(None),
            start: Mutex::new(StartState::default()),
            start_cond: Condvar::new(),
            auto_start: AtomicBool::new(true),
        }
    }

    pub(crate) fn auto_start_enabled(&self) -> bool {
        self.auto_start.load(Ordering::SeqCst)
    }

    pub(crate) fn set_auto_start(&self, enabled: bool) {
        self.auto_start.store(enabled, Ordering::SeqCst);
    }

    pub(crate) fn mark_attempted(&self, key: &SessionKey) {
        self.start.lock().attempted.insert(key.clone());
    }

    fn begin_auto_start(&self, key: &SessionKey) -> Option<u64> {
        let mut start = self.start.lock();
        if start.attempted.contains(key) || start.starting.contains(key) {
            return None;
        }
        start.attempted.insert(key.clone());
        start.starting.insert(key.clone());
        Some(start.epoch)
    }

    pub(crate) fn wait_until_started(&self, key: &SessionKey, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        let mut start = self.start.lock();
        while start.starting.contains(key) {
            let now = Instant::now();
            if now >= deadline {
                break;
            }
            self.start_cond.wait_for(&mut start, deadline - now);
        }
    }

    fn take_completions(&self) -> Vec<AutoStartCompletion> {
        std::mem::take(&mut self.start.lock().completions)
    }

    fn finish_auto_start(
        &self,
        mut completion: AutoStartCompletion,
        started_epoch: u64,
        result: Result<Session, String>,
    ) {
        let mut start = self.start.lock();
        let report = match result {
            Ok(session) if start.epoch == started_epoch => {
                let mut sessions = self.sessions.lock();
                sessions
                    .entry(completion.key.clone())
                    .or_insert_with(|| Arc::new(session));
                completion.result = Ok(());
                true
            }
            Ok(_) => false,
            Err(reason) if start.epoch == started_epoch => {
                completion.result = Err(reason);
                true
            }
            Err(_) => false,
        };
        start.starting.remove(&completion.key);
        if report {
            start.completions.push(completion);
        }
        self.start_cond.notify_all();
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
        {
            let mut start = self.start.lock();
            start.epoch += 1;
            start.completions.clear();
            self.start_cond.notify_all();
        }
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

    fn poll(&self, editor: &mut Editor) -> bool {
        let runtime = self.runtime.lock().upgrade();
        let mut changed = self.process_completions(editor, runtime.as_deref());
        self.auto_start(editor, runtime.as_deref());
        let sessions = self.state.sessions();
        if !sessions.is_empty() {
            for session in &sessions {
                let (events, _logs, exited) = session.drain();
                for event in events {
                    match event {
                        Event::Notification { method, params } => match method.as_str() {
                            "textDocument/publishDiagnostics" => {
                                apply_diagnostics(
                                    editor,
                                    &params,
                                    session.capabilities.encoding,
                                    &session.name,
                                );
                                changed = true;
                            }
                            "window/showMessage" => {
                                if let Some(message) =
                                    params.get("message").and_then(|m| m.as_str())
                                {
                                    editor.chrome.echo = Some(message.to_string());
                                    changed = true;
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
                                changed = true;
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
                        buffer.diagnostics.retain(|diagnostic| {
                            diagnostic.source.as_deref() != Some(&session.name)
                        });
                    }
                    changed = true;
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
        changed
    }

    fn status(&self) -> Option<String> {
        Some(self.state.status_text())
    }
}

impl LspExtension {
    fn process_completions(&self, editor: &mut Editor, runtime: Option<&Runtime>) -> bool {
        let mut changed = false;
        for completion in self.state.take_completions() {
            match completion.result {
                Ok(()) => {
                    let Some(session) = self.state.session(&completion.key) else {
                        continue;
                    };
                    let matches_profile = |buffer: &zako_core::Buffer| {
                        buffer.visibility == BufferVisibility::Shared
                            && Self::language_of(runtime, buffer).as_deref()
                                == Some(completion.profile_id.as_str())
                    };
                    let target = editor
                        .buffer(completion.buffer)
                        .ok()
                        .filter(|buffer| matches_profile(buffer))
                        .map(|_| completion.buffer)
                        .or_else(|| {
                            editor
                                .buffers()
                                .find_map(|(id, buffer)| matches_profile(buffer).then_some(id))
                        });
                    if let Some(id) = target {
                        self.state.register(
                            id,
                            completion.profile_id,
                            completion.lsp_language_id,
                            session,
                        );
                    }
                }
                Err(reason) => {
                    if self.state.session(&completion.key).is_some() {
                        continue;
                    }
                    let message = format!("LSP: error: {}: {reason}", completion.server);
                    editor.chrome.echo = Some(message.clone());
                    self.state.set_exit(message);
                    changed = true;
                }
            }
        }
        changed
    }

    fn auto_start(&self, editor: &Editor, runtime: Option<&Runtime>) {
        if !self.state.auto_start_enabled() {
            return;
        }
        let Some(runtime) = runtime else {
            return;
        };
        let root = workspace_root(&runtime.cwd);
        let globals = runtime.globals();
        let mut candidates: Vec<(BufferId, String, String, ServerSpec, SessionKey)> = Vec::new();
        for (id, buffer) in editor.buffers() {
            if buffer.visibility != BufferVisibility::Shared || buffer.file.is_none() {
                continue;
            }
            let Some(profile) = runtime.profile_for_buffer(buffer) else {
                continue;
            };
            let mut specs = profile.servers.clone();
            if specs.is_empty() {
                specs.push(fallback_server(&profile.lsp_language_id));
            }
            for spec in specs {
                if !spec.auto_start {
                    continue;
                }
                let key = (spec.name.clone(), root.clone());
                if self.state.session(&key).is_some() {
                    continue;
                }
                let lsp_language_id = spec
                    .language_id
                    .clone()
                    .unwrap_or_else(|| profile.lsp_language_id.clone());
                candidates.push((id, profile.id.clone(), lsp_language_id, spec, key));
            }
        }
        for (buffer, profile_id, lsp_language_id, spec, key) in candidates {
            let Some(epoch) = self.state.begin_auto_start(&key) else {
                continue;
            };
            let completion = AutoStartCompletion {
                buffer,
                profile_id,
                lsp_language_id,
                key,
                server: spec.name.clone(),
                result: Ok(()),
            };
            let state = self.state.clone();
            let thread_completion = completion.clone();
            let thread_root = root.clone();
            let thread_globals = globals.clone();
            let spawned = std::thread::Builder::new()
                .name("zako-lsp-start".to_string())
                .spawn(move || {
                    let result = Session::start(&spec, &thread_root, &thread_globals);
                    state.finish_auto_start(thread_completion, epoch, result);
                });
            if let Err(error) = spawned {
                self.state.finish_auto_start(
                    completion,
                    epoch,
                    Err(format!("cannot spawn auto-start thread: {error}")),
                );
            }
        }
    }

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
                for binding in entries {
                    self.state.unbind(id, &binding.language_id);
                    if let Some(session) = self.state.session(&binding.key)
                        && let Some(path) = buffer.as_ref().and_then(|buffer| buffer.file.as_ref())
                    {
                        session.queue_close(&path_to_uri(path));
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
                        && buffer
                            .file
                            .as_deref()
                            .is_some_and(|file| same_file(file, &path))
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
            updates.push((
                id,
                path_to_uri(path),
                buffer.source_version,
                buffer.modified,
                entries,
            ));
        }
        for (id, uri, version, modified, entries) in updates {
            for binding in entries {
                let Some(session) = sessions
                    .iter()
                    .find(|session| (session.name.clone(), session.root.clone()) == binding.key)
                else {
                    continue;
                };
                session.queue_update(&uri, &binding.lsp_language_id, version, || {
                    editor
                        .buffer(id)
                        .map(|buffer| buffer.source_text())
                        .unwrap_or_default()
                });
                if !modified {
                    session.queue_save(&uri, version, || {
                        editor
                            .buffer(id)
                            .map(|buffer| buffer.source_text())
                            .unwrap_or_default()
                    });
                }
            }
        }
    }
}
