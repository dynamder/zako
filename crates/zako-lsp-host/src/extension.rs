//! The extension object: session state, event pumping and status.

use std::path::Path;
use std::sync::Arc;

use parking_lot::Mutex;
use steel::steel_vm::engine::Engine;
use zako_core::Editor;
use zako_lisp::{Extension, Runtime};

use crate::native;
use crate::session::{Session, apply_diagnostics, path_to_uri};

pub(crate) struct LspState {
    session: Mutex<Option<Arc<Session>>>,
    status: Mutex<String>,
}

impl LspState {
    fn new() -> Self {
        Self {
            session: Mutex::new(None),
            status: Mutex::new("off".to_string()),
        }
    }

    pub(crate) fn session(&self) -> Option<Arc<Session>> {
        self.session.lock().clone()
    }

    pub(crate) fn set(&self, session: Option<Arc<Session>>, status: impl Into<String>) {
        *self.session.lock() = session;
        *self.status.lock() = status.into();
    }

    pub(crate) fn status_text(&self) -> String {
        self.status.lock().clone()
    }
}

pub struct LspExtension {
    state: Arc<LspState>,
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
        }
    }
}

impl Extension for LspExtension {
    fn name(&self) -> &'static str {
        "lsp"
    }

    fn register(&self, engine: &mut Engine, runtime: Arc<Runtime>) {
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
        let Some(session) = self.state.session() else {
            return;
        };
        let (notifications, _logs, exited) = session.drain();
        for (method, params) in notifications {
            if method == "textDocument/publishDiagnostics" {
                apply_diagnostics(editor, &params);
            }
        }
        if let Some(reason) = exited {
            self.state.set(None, format!("exited: {reason}"));
            for buffer in editor.buffers.values_mut() {
                buffer.diagnostics.clear();
            }
            return;
        }

        for window_id in editor.selected_frame().leaves() {
            let Some(window) = editor.windows.get(window_id) else {
                continue;
            };
            let Some(buffer) = editor.buffers.get(window.buffer()) else {
                continue;
            };
            let Some(path) = buffer.file.as_ref() else {
                continue;
            };
            let Some(language) = zako_lisp::lang::buffer_language(buffer) else {
                continue;
            };
            let uri = path_to_uri(path);
            session.queue_update(&uri, language.id, buffer.version, || {
                buffer.rope().to_string()
            });
        }
    }

    fn status(&self) -> Option<String> {
        Some(self.state.status_text())
    }
}
