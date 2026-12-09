//! Shared owner-thread state. Natives capture `Arc<Runtime>` so they can lock
//! the editor, read input and publish frames.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;
use zako_core::ids::buffer_from_u64;
use zako_core::{BufferId, ClientId, Editor, InputEvent};
use zako_protocol::{
    ClientEnvelope, ClientMessage, ClientRole, Query, QueryResult, ReplyRoutes, ServerEnvelope,
    ServerMessage, SessionId,
};

use crate::lang::LangState;
use crate::lsp::Session;
use crate::session::{self, Check, CheckKind, Session as ScriptSession, Step as ScriptStepKind};
use crate::state_json;
use crate::task::{Task, TaskResult, TaskStatus, WaitOutcome};
use zako_render::{FrameDisplay, RenderSlot, build_frame};

#[derive(Clone, Debug)]
pub struct ClientState {
    pub role: ClientRole,
    pub context: BufferId,
    pub cwd: PathBuf,
}

#[derive(Clone, Copy, Debug)]
struct EvalContext {
    client: ClientId,
    buffer: BufferId,
    previous_client: Option<ClientId>,
}

pub struct Runtime {
    pub editor: Arc<Mutex<Editor>>,
    /// Client requests. `%next-event` is the only reader.
    pub(crate) mailbox: Receiver<ClientEnvelope>,
    /// Replies to in-flight queries and evals without a per-client route.
    replies: Sender<ServerEnvelope>,
    /// Per-client reply senders installed by a daemon transport.
    reply_routes: ReplyRoutes,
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
    /// Client that submitted the pending eval.
    pending_eval_client: Mutex<Option<ClientId>>,
    /// Monotonic id source for clients that did not bring their own id.
    next_client: AtomicU64,
    /// Connected clients and their private context buffers.
    clients: Mutex<HashMap<ClientId, ClientState>>,
    /// Client whose message is currently being handled.
    current_client: Mutex<Option<ClientId>>,
    /// Active eval context. While set, `%current-buffer` resolves to it and
    /// buffer-list is filtered for that client.
    eval_context: Mutex<Option<EvalContext>>,
    /// Client waiting for the Scheme state document.
    pending_state: Mutex<Option<u64>>,
    pending_state_client: Mutex<Option<ClientId>>,
    pending_state_previous: Mutex<Option<Option<ClientId>>>,
    /// Set by the frontend when it asks for an interrupt. Native loops check
    /// this; the VM safepoint handles Scheme code.
    interrupt_requested: AtomicBool,
    /// Test-only key queue used by Scheme scripts to drive prompt loops.
    test_input: Mutex<VecDeque<InputEvent>>,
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
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        editor: Arc<Mutex<Editor>>,
        mailbox: Receiver<ClientEnvelope>,
        replies: Sender<ServerEnvelope>,
        reply_routes: ReplyRoutes,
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
            reply_routes,
            async_rx,
            async_tx,
            render,
            waiting,
            quit,
            committed_version: AtomicU64::new(0),
            cwd,
            pending_eval: Mutex::new(None),
            pending_eval_client: Mutex::new(None),
            next_client: AtomicU64::new(1),
            clients: Mutex::new(HashMap::new()),
            current_client: Mutex::new(None),
            eval_context: Mutex::new(None),
            pending_state: Mutex::new(None),
            pending_state_client: Mutex::new(None),
            pending_state_previous: Mutex::new(None),
            interrupt_requested: AtomicBool::new(false),
            test_input: Mutex::new(VecDeque::new()),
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

    pub fn queue_test_key(&self, key: &str) {
        self.test_input
            .lock()
            .push_back(InputEvent::Key(zako_core::KeyInput::press(key)));
    }

    pub fn queue_test_paste(&self, text: String) {
        self.test_input.lock().push_back(InputEvent::Paste(text));
    }

    pub fn take_test_input(&self) -> Option<InputEvent> {
        self.test_input.lock().pop_front()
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

    /// Handle one client envelope. The connection is already associated with a
    /// client id; `Attach` may create the private context buffer.
    pub fn handle_client(&self, envelope: ClientEnvelope) -> Option<InputEvent> {
        let ClientEnvelope {
            session: _,
            client,
            body,
        } = envelope;
        let previous = *self.current_client.lock();
        *self.current_client.lock() = client;
        match body {
            ClientMessage::Attach { role, cwd, name } => {
                let id = client
                    .unwrap_or_else(|| ClientId(self.next_client.fetch_add(1, Ordering::SeqCst)));
                self.attach_client(id, role, cwd, name);
                None
            }
            ClientMessage::Detach => {
                if let Some(client) = client {
                    self.detach_client(client);
                }
                None
            }
            ClientMessage::Interrupt => {
                self.request_interrupt();
                None
            }
            ClientMessage::Input(event) => {
                if matches!(self.client_role(client), Some(ClientRole::Cli)) {
                    self.send_to(
                        client,
                        ServerMessage::Status("input is TUI-only".to_string()),
                    );
                    return None;
                }
                Some(event)
            }
            ClientMessage::Quit => {
                self.request_quit();
                Some(InputEvent::Quit)
            }
            ClientMessage::Query { id, query } => match query {
                Query::State => {
                    *self.pending_state.lock() = Some(id);
                    *self.pending_state_client.lock() = client;
                    *self.pending_state_previous.lock() = Some(previous);
                    Some(InputEvent::Async {
                        topic: "zako-client/state".to_string(),
                        payload: String::new(),
                    })
                }
                query => {
                    self.answer_query(client, id, query);
                    None
                }
            },
            ClientMessage::Eval { id, source } => {
                if self.client_role(client) == Some(ClientRole::Tui) {
                    self.send_to(
                        client,
                        ServerMessage::Reply {
                            id,
                            result: QueryResult::Error("eval is CLI-only".to_string()),
                        },
                    );
                    return None;
                }
                *self.pending_eval.lock() = Some(id);
                *self.pending_eval_client.lock() = client;
                // The eval handler installs its own context in
                // `begin_client_eval`; restore the session's client until then.
                *self.current_client.lock() = previous;
                Some(InputEvent::Async {
                    topic: "zako-client/eval".to_string(),
                    payload: source,
                })
            }
        }
    }

    fn client_role(&self, client: Option<ClientId>) -> Option<ClientRole> {
        client.and_then(|id| self.clients.lock().get(&id).map(|state| state.role))
    }

    fn attach_client(&self, id: ClientId, role: ClientRole, cwd: PathBuf, _name: String) {
        if role == ClientRole::Tui
            && self
                .clients
                .lock()
                .values()
                .any(|c| c.role == ClientRole::Tui)
        {
            self.send_to(
                Some(id),
                ServerMessage::Status("only one TUI client is allowed".to_string()),
            );
            return;
        }
        let context = {
            let mut editor = self.editor.lock();
            editor.create_client_buffer(id, &format!(" *client-{}*", id.0))
        };
        self.clients
            .lock()
            .insert(id, ClientState { role, context, cwd });
        self.send_to(
            Some(id),
            ServerMessage::Attached {
                client: id,
                session: SessionId(0),
            },
        );
    }

    fn detach_client(&self, id: ClientId) {
        if let Some(state) = self.clients.lock().remove(&id) {
            let _ = self.editor.lock().kill_buffer(state.context);
        }
        self.send_to(Some(id), ServerMessage::Detached);
    }

    /// Install the reply route for a daemon client. In-process clients keep
    /// using the shared `replies` channel.
    pub fn register_reply(&self, client: ClientId, replies: Sender<ServerEnvelope>) {
        self.reply_routes
            .lock()
            .expect("reply routes")
            .insert(client, replies);
    }

    fn send_to(&self, client: Option<ClientId>, message: ServerMessage) {
        let envelope = ServerEnvelope {
            session: SessionId(0),
            body: message,
        };
        if let Some(client) = client {
            let sender = self
                .reply_routes
                .lock()
                .expect("reply routes")
                .get(&client)
                .cloned();
            if let Some(sender) = sender {
                let _ = sender.send(envelope);
                return;
            }
        }
        let _ = self.replies.send(envelope);
    }

    /// Set up the private context for the eval whose client is pending.
    pub fn begin_client_eval(&self) -> Result<(), String> {
        let client = self
            .pending_eval_client
            .lock()
            .take()
            .or(*self.current_client.lock())
            .ok_or_else(|| "eval has no client".to_string())?;
        let buffer = self
            .clients
            .lock()
            .get(&client)
            .map(|state| state.context)
            .ok_or_else(|| "eval client is not attached".to_string())?;
        let previous_client = *self.current_client.lock();
        *self.current_client.lock() = Some(client);
        *self.eval_context.lock() = Some(EvalContext {
            client,
            buffer,
            previous_client,
        });
        Ok(())
    }

    pub fn end_client_eval(&self) {
        let previous = self
            .eval_context
            .lock()
            .take()
            .map(|context| context.previous_client)
            .unwrap_or(None);
        *self.current_client.lock() = previous;
    }

    /// Buffer that `current-buffer` should resolve to for the active eval, or
    /// the editor's selected buffer outside an eval.
    pub fn current_buffer_id(&self) -> BufferId {
        if let Some(context) = *self.eval_context.lock() {
            return context.buffer;
        }
        self.editor.lock().current_buffer_id()
    }

    /// Change the eval context's buffer; outside an eval this focuses the
    /// editor's selected window.
    pub fn focus_buffer(&self, id: BufferId) -> zako_core::Result<()> {
        let active = *self.eval_context.lock();
        if let Some(context) = active {
            if !self
                .editor
                .lock()
                .buffer_visible_to(id, Some(context.client))
            {
                return Err(zako_core::CoreError::NoSuchBuffer(
                    zako_core::ids::key_to_u64(id),
                ));
            }
            *self.eval_context.lock() = Some(EvalContext {
                buffer: id,
                ..context
            });
            return Ok(());
        }
        let viewer = *self.current_client.lock();
        let mut editor = self.editor.lock();
        if !editor.buffer_visible_to(id, viewer) {
            return Err(zako_core::CoreError::NoSuchBuffer(
                zako_core::ids::key_to_u64(id),
            ));
        }
        editor.focus_buffer(id)
    }

    pub fn current_viewer(&self) -> Option<ClientId> {
        self.eval_context
            .lock()
            .map(|context| context.client)
            .or(*self.current_client.lock())
    }

    pub fn buffer_visible_to_current(&self, id: BufferId) -> bool {
        let viewer = self.current_viewer();
        self.editor.lock().buffer_visible_to(id, viewer)
    }

    pub fn visible_buffer_ids(&self) -> Vec<BufferId> {
        let viewer = self.current_viewer();
        self.editor.lock().visible_buffer_ids(viewer)
    }

    fn answer_query(&self, client: Option<ClientId>, id: u64, query: Query) {
        let result = match query {
            Query::Frame => QueryResult::Frame(Arc::new(self.view())),
            Query::Version => QueryResult::Text(self.committed_version().to_string()),
            Query::BufferText { buffer, start, end } => {
                let editor = self.editor.lock();
                let buffer_id = buffer_from_u64(buffer);
                if !editor.buffer_visible_to(buffer_id, client) {
                    return self.reply(
                        client,
                        id,
                        QueryResult::Error("no such buffer".to_string()),
                    );
                }
                match editor.buffers.get(buffer_id) {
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
        self.reply(client, id, result);
    }

    /// Serialize the Scheme state document and answer the pending query.
    pub fn reply_state(&self, value: &steel::SteelVal) -> Result<(), String> {
        let mut json = state_json::to_json(value)?;
        let id = self
            .pending_state
            .lock()
            .take()
            .ok_or_else(|| "no pending state query".to_string())?;
        let client = *self.pending_state_client.lock();
        if let serde_json::Value::Object(ref mut map) = json {
            map.insert(
                "version".to_string(),
                serde_json::Value::from(self.committed_version()),
            );
        }
        self.reply(client, id, QueryResult::Json(json));
        if let Some(previous) = self.pending_state_previous.lock().take() {
            *self.current_client.lock() = previous;
        }
        Ok(())
    }

    fn reply(&self, client: Option<ClientId>, id: u64, result: QueryResult) {
        self.send_to(client, ServerMessage::Reply { id, result });
    }

    /// Complete the eval whose id is parked in `pending_eval`.
    pub fn reply_eval(&self, result: QueryResult) {
        let id = self.pending_eval.lock().take();
        let client = self
            .eval_context
            .lock()
            .map(|context| context.client)
            .or_else(|| self.pending_eval_client.lock().take());
        if let Some(id) = id {
            self.reply(client, id, result);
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use zako_core::Editor;
    use zako_protocol::ClientRole;
    use zako_render::RenderSlot;

    fn runtime() -> Arc<Runtime> {
        let editor = Arc::new(Mutex::new(Editor::new((80, 24))));
        let (_tx, mailbox) = crossbeam_channel::unbounded();
        let (replies, _rx) = crossbeam_channel::unbounded();
        Runtime::new(
            editor,
            mailbox,
            replies,
            zako_protocol::reply_routes(),
            RenderSlot::new(),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            PathBuf::from("."),
        )
    }

    fn attach(rt: &Runtime, id: ClientId, role: ClientRole) {
        rt.handle_client(ClientEnvelope {
            session: SessionId(0),
            client: Some(id),
            body: ClientMessage::Attach {
                role,
                cwd: PathBuf::from("."),
                name: format!("client-{}", id.0),
            },
        });
    }

    fn names(rt: &Runtime, ids: &[BufferId]) -> Vec<String> {
        let editor = rt.editor.lock();
        ids.iter()
            .map(|id| editor.buffer(*id).expect("buffer").name.clone())
            .collect()
    }

    #[test]
    fn private_context_buffers_are_owner_only() {
        let rt = runtime();
        attach(&rt, ClientId(1), ClientRole::Tui);
        attach(&rt, ClientId(2), ClientRole::Cli);

        let visible = names(&rt, &rt.visible_buffer_ids());
        assert!(visible.iter().any(|name| name == " *client-2*"));
        assert!(!visible.iter().any(|name| name == " *client-1*"));

        *rt.current_client.lock() = Some(ClientId(1));
        let visible = names(&rt, &rt.visible_buffer_ids());
        assert!(visible.iter().any(|name| name == " *client-1*"));
        assert!(!visible.iter().any(|name| name == " *client-2*"));

        rt.detach_client(ClientId(2));
        let visible = names(&rt, &rt.visible_buffer_ids());
        assert!(!visible.iter().any(|name| name == " *client-2*"));
    }

    #[test]
    fn eval_context_switches_current_buffer_and_restores_it() {
        let rt = runtime();
        attach(&rt, ClientId(1), ClientRole::Tui);
        attach(&rt, ClientId(2), ClientRole::Cli);
        let original = rt.editor.lock().current_buffer_id();

        rt.handle_client(ClientEnvelope {
            session: SessionId(0),
            client: Some(ClientId(2)),
            body: ClientMessage::Eval {
                id: 1,
                source: "(current-buffer)".to_string(),
            },
        });
        rt.begin_client_eval().expect("eval context");
        let context = rt.current_buffer_id();
        assert_ne!(context, original);
        assert_eq!(
            rt.editor.lock().buffer(context).expect("context").name,
            " *client-2*"
        );

        rt.end_client_eval();
        assert_eq!(rt.current_buffer_id(), original);
    }
}
