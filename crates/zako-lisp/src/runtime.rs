//! Shared owner-thread state. Natives capture `Arc<Runtime>` so they can lock
//! the editor, read input and publish frames.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;
use zako_core::{Editor, InputEvent};

use crate::lang::LangState;
use crate::lsp::Session;
use crate::session::{self, Check, Session as ScriptSession};
use zako_render::{Chrome, FrameDisplay, RenderSlot, build_frame};

pub struct Runtime {
    pub editor: Arc<Mutex<Editor>>,
    pub input: Receiver<InputEvent>,
    /// Sending half of the same channel, so background threads can inject
    /// events through [`Runtime::post`].
    pub input_tx: Sender<InputEvent>,
    pub render: Arc<RenderSlot>,
    /// True while the owner is blocked in `%next-event`.
    pub waiting: Arc<AtomicBool>,
    pub quit: Arc<AtomicBool>,
    chrome: Mutex<ChromeState>,
    /// Parsers, trees and highlight layers, one per buffer.
    pub(crate) lang: Mutex<LangState>,
    /// The language server, once started.
    pub(crate) lsp: Mutex<Option<Arc<Session>>>,
    pub(crate) lsp_status: Mutex<String>,
    /// Globals defined in the running engine, exported to the language server
    /// so host-provided natives are not reported as free identifiers.
    pub(crate) globals: Mutex<Vec<String>>,
    /// Checks from a headless session script; `None` in the TUI.
    session: Mutex<Option<ScriptSession>>,
    /// First check failure of the session, if any.
    session_failure: Mutex<Option<String>>,
    pub started: Instant,
}

#[derive(Clone, Debug, Default)]
pub struct ChromeState {
    pub minibuffer: Option<(String, String)>,
    pub echo: Option<String>,
    pub echo_error: bool,
}

impl Runtime {
    pub fn new(
        editor: Arc<Mutex<Editor>>,
        input: Receiver<InputEvent>,
        input_tx: Sender<InputEvent>,
        render: Arc<RenderSlot>,
        waiting: Arc<AtomicBool>,
        quit: Arc<AtomicBool>,
    ) -> Arc<Self> {
        Arc::new(Self {
            editor,
            input,
            input_tx,
            render,
            waiting,
            quit,
            chrome: Mutex::new(ChromeState::default()),
            lang: Mutex::new(LangState::default()),
            lsp: Mutex::new(None),
            lsp_status: Mutex::new("off".to_string()),
            globals: Mutex::new(Vec::new()),
            session: Mutex::new(None),
            session_failure: Mutex::new(None),
            started: Instant::now(),
        })
    }

    /// Attach a headless session's check schedule. Only the headless runner
    /// calls this; the TUI never has expectations to evaluate.
    pub fn attach_session(&self, script: ScriptSession) {
        *self.session.lock() = Some(script);
    }

    /// Count one delivered event, so checks scheduled after it become due.
    pub fn advance_session(&self) {
        if let Some(script) = self.session.lock().as_mut() {
            script.advance();
        }
    }

    /// Evaluate checks that belong after the events delivered so far. Called by
    /// `%next-event` before it blocks, i.e. exactly between two events.
    /// Returns false once a check has failed; the caller should stop the script.
    pub fn run_due_checks(&self) -> bool {
        let (source, due) = match self.session.lock().as_mut() {
            Some(script) => (script.source().to_string(), script.take_due()),
            None => return true,
        };
        self.evaluate_checks(&source, due)
    }

    /// Evaluate checks that follow the last event of the script.
    pub fn finish_session(&self) {
        let (source, rest) = match self.session.lock().as_mut() {
            Some(script) => (script.source().to_string(), script.take_remaining()),
            None => return,
        };
        self.evaluate_checks(&source, rest);
    }

    /// Why the session failed, formatted as `file:line: expected/got`.
    pub fn session_failure(&self) -> Option<String> {
        self.session_failure.lock().clone()
    }

    fn evaluate_checks(&self, source: &str, checks: Vec<Check>) -> bool {
        if checks.is_empty() {
            return true;
        }
        let frame = self.build_display();
        let chrome = self.chrome();
        let editor = self.editor.lock();
        for check in checks {
            if let Err(message) = session::evaluate(&check.kind, &editor, &chrome, &frame) {
                let mut failure = self.session_failure.lock();
                if failure.is_none() {
                    *failure = Some(format!("{source}:{}: {message}", check.line));
                }
                return false;
            }
        }
        true
    }

    /// Inject an asynchronous event into the owner's stream. Callable from
    /// any thread; ordering is preserved by the channel.
    pub fn post(&self, topic: impl Into<String>, payload: impl Into<String>) {
        let _ = self.input_tx.send(InputEvent::Async {
            topic: topic.into(),
            payload: payload.into(),
        });
    }

    pub fn set_minibuffer(&self, state: Option<(String, String)>) {
        self.chrome.lock().minibuffer = state;
    }

    pub fn set_echo(&self, message: Option<String>, error: bool) {
        let mut chrome = self.chrome.lock();
        chrome.echo = message.filter(|text| !text.is_empty());
        chrome.echo_error = error;
    }

    pub fn chrome(&self) -> Chrome {
        let chrome = self.chrome.lock().clone();
        Chrome {
            minibuffer: chrome.minibuffer,
            echo: chrome.echo,
            echo_error: chrome.echo_error,
            title: None,
        }
    }

    pub fn request_quit(&self) {
        self.quit.store(true, std::sync::atomic::Ordering::SeqCst);
    }

    pub fn is_quit(&self) -> bool {
        self.quit.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub fn set_globals(&self, globals: Vec<String>) {
        *self.globals.lock() = globals;
    }

    pub fn globals(&self) -> Vec<String> {
        self.globals.lock().clone()
    }

    pub fn lsp_session(&self) -> Option<Arc<Session>> {
        self.lsp.lock().clone()
    }

    pub fn set_lsp(&self, session: Option<Arc<Session>>, status: impl Into<String>) {
        *self.lsp.lock() = session;
        *self.lsp_status.lock() = status.into();
    }

    pub fn lsp_status(&self) -> String {
        self.lsp_status.lock().clone()
    }

    /// Feed server notifications into buffer state.
    pub fn pump_lsp(&self, editor: &mut Editor) {
        let Some(session) = self.lsp_session() else {
            return;
        };
        let (notifications, _logs, exited) = session.drain();
        for (method, params) in notifications {
            if std::env::var_os("ZAKO_LSP_DEBUG").is_some() {
                eprintln!("lsp: event {method}");
            }
            if method == "textDocument/publishDiagnostics" {
                crate::lsp::apply_diagnostics(editor, &params);
            }
        }
        if let Some(reason) = exited {
            self.set_lsp(None, format!("exited: {reason}"));
        }
        // stderr is drained but deliberately not surfaced: servers log timings
        // and progress on every change and would drown the echo area.
    }

    /// Queue full-text sync for every visible buffer with a language.
    pub fn sync_lsp(&self, editor: &Editor) {
        let Some(session) = self.lsp_session() else {
            return;
        };
        for (_, buffer) in editor.buffers.iter() {
            let Some(path) = buffer.file.as_ref() else {
                continue;
            };
            // Fall back to the extension: buffers can be opened programmatically
            // without a major mode running.
            let Some(language) = crate::lang::buffer_language(buffer) else {
                continue;
            };
            let uri = crate::lsp::path_to_uri(path);
            session.queue_update(&uri, language.id, buffer.rope.to_string(), buffer.version);
        }
    }

    pub fn build_display(&self) -> FrameDisplay {
        let chrome = self.chrome();
        let mut editor = self.editor.lock();
        self.pump_lsp(&mut editor);
        self.sync_lsp(&editor);
        self.lang.lock().refresh(&mut editor);
        let selected = editor.selected_window_id();
        editor.ensure_point_visible(selected);
        build_frame(&editor, &chrome)
    }

    pub fn redisplay(&self) {
        let frame = self.build_display();
        self.render.publish(Arc::new(frame));
    }
}

/// Draw an empty frame once the owner is ready.
pub fn empty_frame(editor: &Editor) -> FrameDisplay {
    zako_render::build_frame(editor, &Chrome::default())
}
