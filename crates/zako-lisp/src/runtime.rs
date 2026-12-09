//! Shared owner-thread state. Natives capture `Arc<Runtime>` so they can lock
//! the editor, read input and publish frames.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;
use zako_core::ids::buffer_from_u64;
use zako_core::{Editor, InputEvent};
use zako_protocol::{
    ClientEnvelope, ClientMessage, Query, QueryResult, ServerEnvelope, ServerMessage, SessionId,
};

use crate::lang::LangState;
use crate::lsp::Session;
use crate::session::{self, Check, CheckKind, Session as ScriptSession, Step as ScriptStepKind};
use crate::state_json;
use crate::task::{Task, TaskResult, TaskStatus, WaitOutcome};
use zako_render::{FrameDisplay, RenderSlot, build_frame};

pub struct Runtime {
    pub editor: Arc<Mutex<Editor>>,
    /// Client requests. `%next-event` is the only reader.
    pub(crate) mailbox: Receiver<ClientEnvelope>,
    /// Replies to in-flight queries and evals.
    replies: Sender<ServerEnvelope>,
    /// Background events (`%post-async`, LSP, timers). They are delivered
    /// before the next scripted event so tests can observe them in order.
    pub(crate) async_rx: Receiver<InputEvent>,
    async_tx: Sender<InputEvent>,
    pub render: Arc<RenderSlot>,
    /// True while the owner is blocked in `%next-event`.
    pub waiting: Arc<AtomicBool>,
    pub quit: Arc<AtomicBool>,
    /// Monotonic version of the last committed snapshot. Bumped on publish,
    /// never by a pure view.
    committed_version: AtomicU64,
    /// Session working directory. Natives resolve relative paths against this
    /// instead of the process cwd, so sessions can be isolated later.
    pub cwd: PathBuf,
    /// Client whose eval is running; the reply carries this id.
    pending_eval: Mutex<Option<u64>>,
    /// Client waiting for the Scheme state document.
    pending_state: Mutex<Option<u64>>,
    /// Set by the frontend when it asks for an interrupt. Native loops check
    /// this; the VM safepoint handles Scheme code.
    interrupt_requested: AtomicBool,
    /// Async work owned by the session. Handles stay here until awaited or
    /// taken, so Scheme only ever sees ids.
    tasks: Mutex<HashMap<u64, Arc<Task>>>,
    next_task: AtomicU64,
    /// Parsers, trees and highlight layers, one per buffer.
    pub(crate) lang: Mutex<LangState>,
    /// The language server, once started.
    pub(crate) lsp: Mutex<Option<Arc<Session>>>,
    pub(crate) lsp_status: Mutex<String>,
    /// Globals defined in the running engine, exported to the language server
    /// so host-provided natives are not reported as free identifiers.
    pub(crate) globals: Mutex<Vec<String>>,
    /// Steps from a headless session script; `None` in the TUI.
    session: Mutex<Option<ScriptSession>>,
    /// First failure of the session, if any.
    session_failure: Mutex<Option<String>>,
    /// Script line of the `eval:` currently running, for error attribution.
    eval_line: Mutex<Option<usize>>,
    pub started: Instant,
}

/// What the event pump should do next for a session script.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScriptStep {
    /// A check, a sleep or an action ran; the caller should drain async events
    /// and ask again.
    Continue,
    Event(InputEvent),
    Eval {
        line: usize,
        source: String,
    },
    Done,
}

impl Runtime {
    pub fn new(
        editor: Arc<Mutex<Editor>>,
        mailbox: Receiver<ClientEnvelope>,
        replies: Sender<ServerEnvelope>,
        render: Arc<RenderSlot>,
        waiting: Arc<AtomicBool>,
        quit: Arc<AtomicBool>,
        cwd: PathBuf,
    ) -> Arc<Self> {
        let (async_tx, async_rx) = crossbeam_channel::unbounded();
        Arc::new(Self {
            editor,
            mailbox,
            replies,
            async_rx,
            async_tx,
            render,
            waiting,
            quit,
            committed_version: AtomicU64::new(0),
            cwd,
            pending_eval: Mutex::new(None),
            pending_state: Mutex::new(None),
            interrupt_requested: AtomicBool::new(false),
            tasks: Mutex::new(HashMap::new()),
            next_task: AtomicU64::new(0),
            lang: Mutex::new(LangState::default()),
            lsp: Mutex::new(None),
            lsp_status: Mutex::new("off".to_string()),
            globals: Mutex::new(Vec::new()),
            session: Mutex::new(None),
            session_failure: Mutex::new(None),
            eval_line: Mutex::new(None),
            started: Instant::now(),
        })
    }

    /// Attach a headless session. Only the headless runner calls this; the TUI
    /// never has expectations to evaluate.
    pub fn attach_session(&self, script: ScriptSession) {
        *self.session.lock() = Some(script);
    }

    pub fn has_session(&self) -> bool {
        self.session.lock().is_some()
    }

    /// Advance the script by one step. Checks and sleeps are executed here;
    /// events and evals are handed back to the caller.
    pub fn next_script(&self) -> ScriptStep {
        *self.eval_line.lock() = None;
        let step = {
            let mut session = self.session.lock();
            session.as_mut().and_then(ScriptSession::advance)
        };
        let Some(step) = step else {
            return ScriptStep::Done;
        };
        match step {
            ScriptStepKind::Check(check) => {
                if let Err(message) = self.evaluate_check(&check) {
                    self.record_check_failure(&check, &message);
                    return ScriptStep::Done;
                }
                ScriptStep::Continue
            }
            ScriptStepKind::Sleep(duration) => {
                std::thread::sleep(duration);
                ScriptStep::Continue
            }
            ScriptStepKind::Eval { line, source } => {
                *self.eval_line.lock() = Some(line);
                ScriptStep::Eval { line, source }
            }
            ScriptStepKind::Event(event) => ScriptStep::Event(event),
        }
    }

    /// Evaluate the checks left after the command loop stopped (for example
    /// after `C-x C-c`). Events and evals cannot run without the engine.
    pub fn finish_session(&self) {
        while let ScriptStep::Continue = self.next_script() {}
    }

    /// Why the session failed, formatted as `file:line: expected/got`.
    pub fn session_failure(&self) -> Option<String> {
        self.session_failure.lock().clone()
    }

    pub fn session_failed(&self) -> bool {
        self.session_failure.lock().is_some()
    }

    /// Record a Scheme `eval:` error. The line is set by `next_script` right
    /// before the eval event is handed to the command loop.
    pub fn session_eval_failed(&self, message: String) {
        let line = self.eval_line.lock().take();
        let source = self.session_source();
        let formatted = match line {
            Some(line) => format!("{source}:{line}: eval: {message}"),
            None => format!("{source}: eval: {message}"),
        };
        self.record_failure(formatted);
    }

    fn session_source(&self) -> String {
        self.session
            .lock()
            .as_ref()
            .map(|session| session.source().to_string())
            .unwrap_or_default()
    }

    fn evaluate_check(&self, check: &Check) -> Result<(), String> {
        match &check.kind {
            CheckKind::Snapshot { name } => self.evaluate_snapshot(name),
            kind => {
                self.poll_lsp();
                self.finalize();
                let frame = self.view();
                let editor = self.editor.lock();
                session::evaluate(kind, &editor, &frame)
            }
        }
    }

    fn evaluate_snapshot(&self, name: &str) -> Result<(), String> {
        self.poll_lsp();
        self.finalize();
        let frame = self.view();
        let (path, bless) = {
            let session = self.session.lock();
            let session = session
                .as_ref()
                .ok_or_else(|| "snapshot 需要 session 上下文".to_string())?;
            (session.snapshot_path(name), session.bless())
        };
        let editor = self.editor.lock();
        let actual = session::snapshot(&frame, &editor);
        drop(editor);

        if bless {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent)
                    .map_err(|error| format!("创建快照目录 {} 失败: {error}", parent.display()))?;
            }
            let unchanged = std::fs::read_to_string(&path)
                .map(|previous| previous.replace("\r\n", "\n") == actual)
                .unwrap_or(false);
            if !unchanged {
                std::fs::write(&path, &actual)
                    .map_err(|error| format!("写快照 {} 失败: {error}", path.display()))?;
            }
            return Ok(());
        }

        let expected = std::fs::read_to_string(&path)
            .map(|text| text.replace("\r\n", "\n"))
            .map_err(|error| {
                format!(
                    "读取快照 {} 失败: {error}\n  用 --bless 生成基线",
                    path.display()
                )
            })?;
        session::compare_snapshot(&expected, &actual)
            .map_err(|message| format!("{message}\n  快照: {}", path.display()))
    }

    fn record_check_failure(&self, check: &Check, message: &str) {
        let source = self.session_source();
        let message = format!("{source}:{}: {message}", check.line);
        self.poll_lsp();
        self.finalize();
        let frame = self.view();
        let editor = self.editor.lock();
        let actual = session::snapshot(&frame, &editor);
        let text = session::frame_text(&frame);
        drop(editor);

        let dir = artifact_dir(&source);
        let mut message = message;
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::fs::write(dir.join("actual.frame"), &actual);
        let _ = std::fs::write(dir.join("actual.txt"), &text);
        let _ = std::fs::write(dir.join("failure.txt"), &message);
        message.push_str(&format!("\n  完整帧: {}", dir.join("actual.txt").display()));
        self.record_failure(message);
    }

    fn record_failure(&self, message: String) {
        let mut failure = self.session_failure.lock();
        if failure.is_none() {
            *failure = Some(message);
        }
    }

    /// Inject an asynchronous event into the owner's stream. Callable from
    /// any thread; ordering is preserved by the channel.
    pub fn post(&self, topic: impl Into<String>, payload: impl Into<String>) {
        let _ = self.async_tx.send(InputEvent::Async {
            topic: topic.into(),
            payload: payload.into(),
        });
    }

    pub fn set_minibuffer(&self, state: Option<(String, String)>) {
        self.editor.lock().chrome.minibuffer = state;
    }

    pub fn set_echo(&self, message: Option<String>, error: bool) {
        let mut editor = self.editor.lock();
        editor.chrome.echo = message.filter(|text| !text.is_empty());
        editor.chrome.echo_error = error;
    }

    pub fn committed_version(&self) -> u64 {
        self.committed_version.load(Ordering::SeqCst)
    }

    pub fn request_interrupt(&self) {
        self.interrupt_requested.store(true, Ordering::SeqCst);
    }

    pub fn clear_interrupt(&self) {
        self.interrupt_requested.store(false, Ordering::SeqCst);
    }

    pub fn interrupt_requested(&self) -> bool {
        self.interrupt_requested.load(Ordering::SeqCst)
    }
    pub fn start_task(&self, kind: impl Into<String>) -> (u64, Arc<Task>) {
        let id = self.next_task.fetch_add(1, Ordering::SeqCst) + 1;
        let task = Arc::new(Task::new(kind));
        let mut tasks = self.tasks.lock();
        if tasks.len() >= 64 {
            let finished: Vec<u64> = tasks
                .iter()
                .filter(|(_, task)| task.status() != TaskStatus::Running)
                .map(|(id, _)| *id)
                .collect();
            for id in finished {
                tasks.remove(&id);
            }
        }
        tasks.insert(id, task.clone());
        (id, task)
    }

    pub fn finish_task(&self, id: u64, result: TaskResult) {
        let task = self.tasks.lock().get(&id).cloned();
        if let Some(task) = task
            && task.finish(result)
        {
            self.post("zako-task/done", id.to_string());
        }
    }

    /// Wait for a task without reading input. Mirrors Emacs
    /// `accept-process-output`: the keyboard stays queued.
    pub fn await_task(&self, id: u64) -> Option<(String, WaitOutcome)> {
        let task = self.tasks.lock().get(&id).cloned()?;
        let kind = task.kind.clone();
        let outcome = task.wait(&self.interrupt_requested);
        self.tasks.lock().remove(&id);
        Some((kind, outcome))
    }

    pub fn take_task(&self, id: u64) -> Option<(String, TaskResult)> {
        let task = self.tasks.lock().get(&id).cloned()?;
        let kind = task.kind.clone();
        let result = task.take()?;
        self.tasks.lock().remove(&id);
        Some((kind, result))
    }

    pub fn cancel_task(&self, id: u64) {
        if let Some(task) = self.tasks.lock().get(&id).cloned() {
            task.cancel();
        }
    }

    pub fn task_list(&self) -> Vec<(u64, String, TaskStatus)> {
        let mut tasks: Vec<(u64, String, TaskStatus)> = self
            .tasks
            .lock()
            .iter()
            .map(|(id, task)| (*id, task.kind.clone(), task.status()))
            .collect();
        tasks.sort_by_key(|(id, _, _)| *id);
        tasks
    }

    /// Handle one client request. Returns an input event when the request is
    /// meant for the Scheme command loop; control requests are answered here.
    pub fn handle_client(&self, message: ClientMessage) -> Option<InputEvent> {
        match message {
            ClientMessage::Input(event) => Some(event),
            ClientMessage::Quit => {
                self.request_quit();
                Some(InputEvent::Quit)
            }
            ClientMessage::Query { id, query } => match query {
                Query::State => {
                    *self.pending_state.lock() = Some(id);
                    Some(InputEvent::Async {
                        topic: "zako-client/state".to_string(),
                        payload: String::new(),
                    })
                }
                query => {
                    self.answer_query(id, query);
                    None
                }
            },
            ClientMessage::Eval { id, source } => {
                *self.pending_eval.lock() = Some(id);
                Some(InputEvent::Async {
                    topic: "zako-client/eval".to_string(),
                    payload: source,
                })
            }
        }
    }

    fn answer_query(&self, id: u64, query: Query) {
        let result = match query {
            Query::Frame => QueryResult::Frame(Arc::new(self.view())),
            Query::Version => QueryResult::Text(self.committed_version().to_string()),
            Query::BufferText { buffer, start, end } => {
                let editor = self.editor.lock();
                match editor.buffers.get(buffer_from_u64(buffer)) {
                    Some(buffer) => {
                        let len = buffer.len();
                        let start = start.min(len);
                        let end = end.min(len).max(start);
                        QueryResult::Text(buffer.rope.slice(start..end).to_string())
                    }
                    None => QueryResult::Error("no such buffer".to_string()),
                }
            }
            Query::State => QueryResult::Error("state is answered by Scheme".to_string()),
        };
        self.reply(id, result);
    }

    /// Serialize the Scheme state document and answer the pending query.
    pub fn reply_state(&self, value: &steel::SteelVal) -> Result<(), String> {
        let mut json = state_json::to_json(value)?;
        let id = self
            .pending_state
            .lock()
            .take()
            .ok_or_else(|| "no pending state query".to_string())?;
        if let serde_json::Value::Object(ref mut map) = json {
            map.insert(
                "version".to_string(),
                serde_json::Value::from(self.committed_version()),
            );
        }
        self.reply(id, QueryResult::Json(json));
        Ok(())
    }

    fn reply(&self, id: u64, result: QueryResult) {
        let _ = self.replies.send(ServerEnvelope {
            session: SessionId(0),
            body: ServerMessage::Reply { id, result },
        });
    }

    /// Complete the eval whose id is parked in `pending_eval`.
    pub fn reply_eval(&self, result: QueryResult) {
        if let Some(id) = self.pending_eval.lock().take() {
            self.reply(id, result);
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
            for (_, buffer) in editor.buffers.iter_mut() {
                buffer.diagnostics.clear();
            }
        }
        // stderr is drained but deliberately not surfaced: servers log timings
        // and progress on every change and would drown the echo area.
    }

    /// Queue full-text sync for every buffer visible in the selected frame.
    pub fn sync_lsp(&self, editor: &Editor) {
        let Some(session) = self.lsp_session() else {
            return;
        };
        for window_id in editor.selected_frame().leaves() {
            let Some(window) = editor.windows.get(window_id) else {
                continue;
            };
            let Some(buffer) = editor.buffers.get(window.buffer) else {
                continue;
            };
            let Some(path) = buffer.file.as_ref() else {
                continue;
            };
            // Fall back to the extension: buffers can be opened programmatically
            // without a major mode running.
            let Some(language) = crate::lang::buffer_language(buffer) else {
                continue;
            };
            let uri = crate::lsp::path_to_uri(path);
            session.queue_update(&uri, language.id, buffer.version, || {
                buffer.rope.to_string()
            });
        }
    }

    /// Normalize the model before a frame is built. This is the only phase
    /// allowed to mutate the editor after update returned.
    pub fn finalize(&self) {
        let mut editor = self.editor.lock();
        self.finalize_locked(&mut editor);
    }

    fn finalize_locked(&self, editor: &mut Editor) {
        self.lang.lock().refresh(editor);
        let selected = editor.selected_window_id();
        editor.ensure_point_visible(selected);
    }

    /// Drain LSP notifications and queue document syncs. This is an event-pump
    /// concern, not a render concern: `view` and `commit` stay I/O-free.
    pub fn poll_lsp(&self) {
        let mut editor = self.editor.lock();
        self.pump_lsp(&mut editor);
        self.sync_lsp(&editor);
    }

    /// Pure view: builds a frame from the committed model, never mutates it.
    pub fn view(&self) -> FrameDisplay {
        let editor = self.editor.lock();
        build_frame(&editor)
    }

    /// Finalize, publish and bump the committed version.
    pub fn commit(&self) {
        let mut editor = self.editor.lock();
        self.finalize_locked(&mut editor);
        let frame = build_frame(&editor);
        drop(editor);
        self.committed_version.fetch_add(1, Ordering::SeqCst);
        self.render.publish(Arc::new(frame));
    }

    pub fn redisplay(&self) {
        self.poll_lsp();
        self.commit();
    }
}

fn artifact_dir(source: &str) -> PathBuf {
    let stem = Path::new(source)
        .file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_else(|| "session".to_string());
    Path::new("target").join("zako-sessions").join(stem)
}

/// Draw an empty frame once the owner is ready.
pub fn empty_frame(editor: &Editor) -> FrameDisplay {
    build_frame(editor)
}
