//! Shared owner-thread state. Natives capture `Arc<Runtime>` so they can lock
//! the editor, read input and publish frames.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Instant;

use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;
use zako_core::ids::buffer_from_u64;
use zako_core::{BufferId, ClientId, Editor, InputEvent};
use zako_protocol::{
    ClientEnvelope, ClientMessage, ClientRole, Query, QueryResult, ReplyRoutes, ServerEnvelope,
    ServerMessage, SessionId,
};

use crate::extension::{Extension, Extensions};
use crate::lang::LangState;
use crate::process::{ProcessRegistry, ProcessRow, ProcessSpec};
use crate::task::{Task, TaskResult, TaskStatus, WaitOutcome};
use zako_render::{FrameDisplay, RenderSlot, build_frame};

#[derive(Clone, Debug)]
pub struct ClientState {
    pub role: ClientRole,
    pub context: BufferId,
    pub cwd: PathBuf,
    routed: bool,
}

/// Whether a connection has completed `Attach`, and as which role.
///
/// The owner is the only writer; a message with no matching `ClientState` is
/// [`Attachment::Unattached`] and must be rejected instead of being queued as
/// work or counted as a command-loop failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Attachment {
    Unattached,
    Attached(ClientRole),
}

#[derive(Clone, Copy, Debug)]
struct PendingRequest {
    id: u64,
    client: Option<ClientId>,
}

#[derive(Clone, Copy, Debug)]
struct EvalContext {
    token: u64,
    request: PendingRequest,
    client: ClientId,
    buffer: BufferId,
    replied: bool,
}

type OwnedTask = (Option<ClientId>, Arc<Task>);

#[derive(Clone, Debug)]
pub(crate) struct AsyncEvent {
    pub event: InputEvent,
    pub task_owner: Option<ClientId>,
}

#[derive(Debug)]
struct PendingEval {
    token: u64,
    request: PendingRequest,
    source: String,
    notified: bool,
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
    pub(crate) async_rx: Receiver<AsyncEvent>,
    async_tx: Sender<AsyncEvent>,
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
    /// Directory holding the generated manual (`lisp/doc`); set once the core
    /// directory is resolved.
    doc_dir: Mutex<Option<PathBuf>>,
    /// Evals waiting for the command loop, in arrival order.
    pending_eval: Mutex<VecDeque<PendingEval>>,
    /// Monotonic id source for eval events and contexts.
    next_eval: AtomicU64,
    /// Clients whose attach was refused; every later message is ignored.
    rejected: Mutex<HashSet<ClientId>>,
    /// Monotonic id source for clients that did not bring their own id.
    next_client: AtomicU64,
    /// Connected clients and their private context buffers.
    clients: Mutex<HashMap<ClientId, ClientState>>,
    /// Active eval contexts, innermost last. Only an owner-driven event may
    /// push one; primitives cannot pop or replace it with another client.
    eval_contexts: Mutex<Vec<EvalContext>>,
    load_paths: Mutex<Vec<PathBuf>>,
    /// Set by the frontend when it asks for an interrupt. Native loops check
    /// this; the VM safepoint handles Scheme code.
    interrupt_requested: AtomicBool,
    tui_only_quit: AtomicBool,
    non_tui_scopes: AtomicUsize,
    /// Viewer for task primitives while a real task-completion event is
    /// dispatched outside an eval. Normal evals always take precedence.
    task_viewer: Mutex<Option<ClientId>>,
    /// Async work owned by the session, tagged with the viewer that spawned
    /// it so another client cannot list, await, cancel or take its result.
    tasks: Mutex<HashMap<u64, OwnedTask>>,
    next_task: AtomicU64,
    /// Parsers, trees and highlight layers, one per buffer.
    pub(crate) lang: Mutex<LangState>,
    /// Child processes started by `%process-start`, owned per viewer.
    processes: ProcessRegistry,
    /// Host services (language server today, anything process-shaped later).
    extensions: Extensions,
    /// Globals defined in the running engine, exported to extensions that need
    /// the host's native names.
    pub(crate) globals: Mutex<Vec<String>>,
    pub started: Instant,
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
        extensions: Extensions,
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
            doc_dir: Mutex::new(None),
            pending_eval: Mutex::new(VecDeque::new()),
            next_eval: AtomicU64::new(0),
            rejected: Mutex::new(HashSet::new()),
            next_client: AtomicU64::new(1),
            clients: Mutex::new(HashMap::new()),
            eval_contexts: Mutex::new(Vec::new()),
            load_paths: Mutex::new(Vec::new()),
            interrupt_requested: AtomicBool::new(false),
            tui_only_quit: AtomicBool::new(false),
            non_tui_scopes: AtomicUsize::new(0),
            task_viewer: Mutex::new(None),
            tasks: Mutex::new(HashMap::new()),
            next_task: AtomicU64::new(0),
            lang: Mutex::new(LangState::default()),
            processes: ProcessRegistry::default(),
            extensions,
            globals: Mutex::new(Vec::new()),
            started: Instant::now(),
        })
    }

    /// Inject an asynchronous event into the owner's stream. Callable from
    /// any thread; ordering is preserved by the channel.
    pub fn post(&self, topic: impl Into<String>, payload: impl Into<String>) {
        self.post_owned(None, topic, payload);
    }

    pub(crate) fn post_owned(
        &self,
        owner: Option<ClientId>,
        topic: impl Into<String>,
        payload: impl Into<String>,
    ) {
        let _ = self.async_tx.send(AsyncEvent {
            event: InputEvent::Async {
                topic: topic.into(),
                payload: payload.into(),
            },
            task_owner: owner,
        });
    }

    pub(crate) fn post_task_done(
        &self,
        owner: Option<ClientId>,
        topic: impl Into<String>,
        payload: impl Into<String>,
    ) {
        self.post_owned(owner, topic, payload);
    }

    pub fn set_task_viewer(&self, owner: Option<ClientId>) {
        *self.task_viewer.lock() = owner;
    }

    fn current_task_viewer(&self) -> Option<ClientId> {
        self.current_viewer().or_else(|| *self.task_viewer.lock())
    }

    pub fn enter_non_tui_scope(&self) {
        self.non_tui_scopes.fetch_add(1, Ordering::SeqCst);
    }

    pub fn leave_non_tui_scope(&self) {
        let mut depth = self.non_tui_scopes.load(Ordering::SeqCst);
        while depth > 0 {
            match self.non_tui_scopes.compare_exchange_weak(
                depth,
                depth - 1,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => return,
                Err(actual) => depth = actual,
            }
        }
    }

    /// Remember where the generated manual lives. `core_dir` is `lisp/core`, so
    /// the manual is its sibling `lisp/doc`.
    pub fn set_core_dir(&self, core_dir: &Path) {
        *self.doc_dir.lock() = core_dir.parent().map(|dir| dir.join("doc"));
    }

    pub fn doc_dir(&self) -> Option<PathBuf> {
        self.doc_dir.lock().clone()
    }

    pub fn set_minibuffer(&self, state: Option<(String, String)>) -> zako_core::Result<()> {
        let mut editor = self.editor.lock();
        match state {
            Some((prompt, input)) => editor.show_minibuffer(&prompt, &input),
            None => editor.hide_minibuffer(),
        }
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
        let owner = self.current_task_viewer();
        let mut tasks = self.tasks.lock();
        if tasks.len() >= 64 {
            let finished: Vec<u64> = tasks
                .iter()
                .filter(|(_, (_, task))| task.status() != TaskStatus::Running)
                .map(|(id, _)| *id)
                .collect();
            for id in finished {
                tasks.remove(&id);
            }
        }
        tasks.insert(id, (owner, task.clone()));
        (id, task)
    }

    pub fn finish_task(&self, id: u64, result: TaskResult) {
        let task = self
            .tasks
            .lock()
            .get(&id)
            .map(|(owner, task)| (*owner, task.clone()));
        if let Some((owner, task)) = task
            && task.finish(result)
        {
            self.post_task_done(owner, "zako-task/done", id.to_string());
        }
    }

    fn owned_task(&self, id: u64) -> Option<Arc<Task>> {
        let tasks = self.tasks.lock();
        let (owner, task) = tasks.get(&id)?;
        (*owner == self.current_task_viewer()).then(|| task.clone())
    }

    /// Wait for a task without reading input. Mirrors Emacs
    /// `accept-process-output`: the keyboard stays queued.
    pub fn await_task(&self, id: u64) -> Option<(String, WaitOutcome)> {
        let task = self.owned_task(id)?;
        let kind = task.kind.clone();
        let outcome = task.wait(&self.interrupt_requested);
        self.tasks.lock().remove(&id);
        Some((kind, outcome))
    }

    pub fn take_task(&self, id: u64) -> Option<(String, TaskResult)> {
        let task = self.owned_task(id)?;
        let kind = task.kind.clone();
        let result = task.take()?;
        self.tasks.lock().remove(&id);
        Some((kind, result))
    }

    pub fn cancel_task(&self, id: u64) {
        if let Some(task) = self.owned_task(id) {
            task.cancel();
        }
    }

    pub fn task_list(&self) -> Vec<(u64, String, TaskStatus)> {
        let viewer = self.current_task_viewer();
        let mut tasks: Vec<(u64, String, TaskStatus)> = self
            .tasks
            .lock()
            .iter()
            .filter(|(_, (owner, _))| *owner == viewer)
            .map(|(id, (_, task))| (*id, task.kind.clone(), task.status()))
            .collect();
        tasks.sort_by_key(|(id, _, _)| *id);
        tasks
    }

    pub fn process_start(self: &Arc<Self>, spec: ProcessSpec) -> Result<u64, String> {
        let owner = self.current_task_viewer();
        self.processes.start(Arc::downgrade(self), owner, spec)
    }

    pub fn process_write(&self, id: u64, text: &str) -> Result<(), String> {
        let viewer = self.current_task_viewer();
        self.processes.write(viewer, id, text)
    }

    pub fn process_kill(&self, id: u64) -> Result<(), String> {
        let viewer = self.current_task_viewer();
        self.processes.kill(viewer, id)
    }

    pub fn process_list(&self) -> Vec<ProcessRow> {
        let viewer = self.current_task_viewer();
        self.processes.list(viewer)
    }

    /// Handle one client envelope. The connection is already associated with a
    /// client id; `Attach` may create the private context buffer.
    pub fn handle_client(&self, envelope: ClientEnvelope) -> Option<InputEvent> {
        let ClientEnvelope {
            session: _,
            client,
            body,
        } = envelope;

        if let Some(id) = client
            && self.rejected.lock().contains(&id)
        {
            if matches!(&body, ClientMessage::Detach) {
                self.detach_client(id);
            } else {
                self.send_to(
                    Some(id),
                    ServerMessage::Status("connection was rejected".to_string()),
                );
            }
            return None;
        }

        let attachment = self.attachment(client);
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
                if attachment == Attachment::Unattached {
                    self.send_to(
                        client,
                        ServerMessage::Status("attach before interrupting".to_string()),
                    );
                } else {
                    self.request_interrupt();
                }
                None
            }
            // The daemon listener answers `Probe` before it reaches the owner,
            // so a busy owner still reports liveness.
            ClientMessage::Probe => None,
            ClientMessage::Input(event) => match attachment {
                Attachment::Attached(ClientRole::Tui) => Some(event),
                Attachment::Attached(ClientRole::Cli) => {
                    self.send_to(
                        client,
                        ServerMessage::Status("input is TUI-only".to_string()),
                    );
                    None
                }
                Attachment::Unattached => {
                    self.send_to(
                        client,
                        ServerMessage::Status("attach before sending input".to_string()),
                    );
                    None
                }
            },
            ClientMessage::Quit => match attachment {
                Attachment::Attached(ClientRole::Tui) => {
                    self.request_quit();
                    Some(InputEvent::Quit)
                }
                Attachment::Attached(ClientRole::Cli) => {
                    self.send_to(
                        client,
                        ServerMessage::Status("quit is TUI-only".to_string()),
                    );
                    None
                }
                Attachment::Unattached => {
                    self.send_to(
                        client,
                        ServerMessage::Status("attach before quitting".to_string()),
                    );
                    None
                }
            },
            ClientMessage::Query { id, query } => {
                match attachment {
                    Attachment::Unattached => self.reply(
                        client,
                        id,
                        QueryResult::Error("attach before querying".to_string()),
                    ),
                    Attachment::Attached(_) => self.answer_query(client, id, query),
                }
                None
            }
            ClientMessage::Eval { id, source } => match attachment {
                Attachment::Attached(ClientRole::Cli) => {
                    if let Err(message) = crate::engine::ensure_eval_depth(&source) {
                        self.reply(client, id, QueryResult::Error(message));
                        return None;
                    }
                    let token = self.next_eval.fetch_add(1, Ordering::SeqCst) + 1;
                    self.pending_eval.lock().push_back(PendingEval {
                        token,
                        request: PendingRequest { id, client },
                        source,
                        notified: false,
                    });
                    Some(InputEvent::Async {
                        topic: "zako-client/eval".to_string(),
                        payload: token.to_string(),
                    })
                }
                Attachment::Attached(ClientRole::Tui) => {
                    self.reply(
                        client,
                        id,
                        QueryResult::Error("eval is CLI-only".to_string()),
                    );
                    None
                }
                Attachment::Unattached => {
                    self.reply(
                        client,
                        id,
                        QueryResult::Error("attach before evaluating".to_string()),
                    );
                    None
                }
            },
        }
    }

    fn attachment(&self, client: Option<ClientId>) -> Attachment {
        match client.and_then(|id| self.clients.lock().get(&id).map(|state| state.role)) {
            Some(role) => Attachment::Attached(role),
            None => Attachment::Unattached,
        }
    }

    #[cfg(test)]
    fn client_role(&self, client: Option<ClientId>) -> Option<ClientRole> {
        match self.attachment(client) {
            Attachment::Attached(role) => Some(role),
            Attachment::Unattached => None,
        }
    }

    fn attach_client(&self, id: ClientId, role: ClientRole, cwd: PathBuf, _name: String) {
        if self.clients.lock().contains_key(&id) {
            self.send_to(
                Some(id),
                ServerMessage::Status("connection is already attached".to_string()),
            );
            return;
        }
        let role_conflict = role == ClientRole::Tui
            && self.clients.lock().iter().any(|(owner, state)| {
                if *owner == id || state.role != ClientRole::Tui {
                    return false;
                }
                if !state.routed {
                    return true;
                }
                self.reply_routes.role_of(*owner) == Some(ClientRole::Tui)
            });
        if role_conflict {
            self.send_to(
                Some(id),
                ServerMessage::Status("only one TUI client is allowed".to_string()),
            );
            self.rejected.lock().insert(id);
            self.reply_routes.clear_role(id);
            self.reply_routes.close(id);
            return;
        }
        let context = {
            let mut editor = self.editor.lock();
            editor.create_client_buffer(id, &format!(" *client-{}*", id.0))
        };
        let routed = self.reply_routes.role_state(id).is_some();
        let reader_claimed = self.reply_routes.role_of(id) == Some(role);
        self.clients.lock().insert(
            id,
            ClientState {
                role,
                context,
                cwd,
                routed,
            },
        );
        self.reply_routes.set_role(id, role);
        if !reader_claimed {
            self.send_to(
                Some(id),
                ServerMessage::Attached {
                    client: id,
                    session: SessionId(0),
                },
            );
        }
    }

    fn detach_client(&self, id: ClientId) {
        if let Some(state) = self.clients.lock().remove(&id) {
            let _ = self.editor.lock().kill_buffer_for(state.context, Some(id));
        }
        self.rejected.lock().remove(&id);
        if self.reply_routes.role_state(id).is_none() {
            self.send_to(Some(id), ServerMessage::Detached);
        }
    }

    fn send_to(&self, client: Option<ClientId>, message: ServerMessage) {
        let envelope = || ServerEnvelope {
            session: SessionId(0),
            body: message.clone(),
        };
        if let Some(client) = client
            && self.reply_routes.send(client, envelope())
        {
            return;
        }
        let _ = self.replies.send(envelope());
    }

    /// Start the eval whose one-shot event token is `token`.
    ///
    /// Only the owner-driven event pump can hand out a token, and a context
    /// cannot be started while another one is active. A client that detached
    /// between queueing the eval and starting it is answered with an error
    /// instead of raising a command-loop error.
    pub fn begin_client_eval(&self, token: u64) -> Result<Option<String>, String> {
        self.clear_load_paths();
        let mut contexts = self.eval_contexts.lock();
        if !contexts.is_empty() {
            return Err("eval context already active".to_string());
        }
        let pending = {
            let mut pending = self.pending_eval.lock();
            let Some(position) = pending.iter().position(|entry| entry.token == token) else {
                return Err(format!("no such eval event: {token}"));
            };
            pending.remove(position).expect("position checked")
        };
        let PendingEval {
            token,
            request,
            source,
            ..
        } = pending;
        let Some(client) = request.client else {
            drop(contexts);
            self.reply(
                request.client,
                request.id,
                QueryResult::Error("eval has no client".to_string()),
            );
            return Ok(None);
        };
        let context = self.clients.lock().get(&client).map(|state| state.context);
        let Some(buffer) = context else {
            drop(contexts);
            self.reply(
                request.client,
                request.id,
                QueryResult::Error("eval client is not attached".to_string()),
            );
            return Ok(None);
        };
        contexts.push(EvalContext {
            token,
            request,
            client,
            buffer,
            replied: false,
        });
        Ok(Some(source))
    }

    /// True for the buffer that holds a client's eval context. Killing it
    /// would leave that client pointed at a dead buffer.
    pub fn is_client_context_buffer(&self, id: BufferId) -> bool {
        self.clients
            .lock()
            .values()
            .any(|state| state.context == id)
    }

    pub fn end_client_eval(&self, token: u64) -> Result<(), String> {
        let mut contexts = self.eval_contexts.lock();
        match contexts.last() {
            Some(context) if context.token == token => {
                contexts.pop();
            }
            _ => return Err(format!("eval context token mismatch: {token}")),
        }
        drop(contexts);
        self.clear_load_paths();
        self.requeue_pending_eval_events();
        Ok(())
    }

    fn requeue_pending_eval_events(&self) {
        let tokens = {
            let mut pending = self.pending_eval.lock();
            let mut tokens = Vec::new();
            for entry in pending.iter_mut() {
                if entry.notified {
                    entry.notified = false;
                    tokens.push(entry.token);
                }
            }
            tokens
        };
        for token in tokens {
            self.post("zako-client/eval", token.to_string());
        }
    }

    pub fn mark_eval_notified(&self, token: u64) {
        let mut pending = self.pending_eval.lock();
        if let Some(entry) = pending.iter_mut().find(|entry| entry.token == token) {
            entry.notified = true;
        }
    }

    /// Buffer that `current-buffer` should resolve to for the active eval, or
    /// the editor's selected buffer outside an eval.
    pub fn current_buffer_id(&self) -> BufferId {
        if let Some(context) = self.eval_contexts.lock().last() {
            return context.buffer;
        }
        self.editor.lock().current_buffer_id()
    }

    /// Change the eval context's buffer; outside an eval this focuses the
    /// editor's selected window.
    pub fn focus_buffer(&self, id: BufferId) -> zako_core::Result<()> {
        let active = self.eval_contexts.lock().last().cloned();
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
            if let Some(last) = self.eval_contexts.lock().last_mut()
                && last.token == context.token
            {
                last.buffer = id;
            }
            return Ok(());
        }
        let mut editor = self.editor.lock();
        if !editor.buffer_visible_to(id, None) {
            return Err(zako_core::CoreError::NoSuchBuffer(
                zako_core::ids::key_to_u64(id),
            ));
        }
        editor.focus_buffer(id)
    }

    pub fn current_viewer(&self) -> Option<ClientId> {
        self.eval_contexts
            .lock()
            .last()
            .map(|context| context.client)
    }

    pub fn buffer_visible_to_current(&self, id: BufferId) -> bool {
        let viewer = self.current_viewer();
        self.editor.lock().buffer_visible_to(id, viewer)
    }

    pub fn push_load_path(&self, path: PathBuf) {
        self.load_paths.lock().push(path);
    }

    pub fn pop_load_path(&self) {
        self.load_paths.lock().pop();
    }

    pub fn clear_load_paths(&self) {
        self.load_paths.lock().clear();
    }

    pub fn resolve_load_path(&self, path: &str) -> PathBuf {
        let path = PathBuf::from(path);
        if path.is_absolute() {
            return path;
        }
        if let Some(current) = self.load_paths.lock().last().cloned()
            && let Some(parent) = current.parent()
        {
            return parent.join(&path);
        }
        let base = self
            .current_viewer()
            .and_then(|client| {
                self.clients
                    .lock()
                    .get(&client)
                    .map(|state| state.cwd.clone())
            })
            .unwrap_or_else(|| self.cwd.clone());
        base.join(path)
    }

    pub fn listed_buffer_ids(&self) -> Vec<BufferId> {
        self.editor.lock().listed_buffer_ids()
    }

    fn answer_query(&self, client: Option<ClientId>, id: u64, query: Query) {
        let result = match query {
            Query::Frame => QueryResult::Frame(Arc::new(self.view())),
            Query::SnapshotVersion => QueryResult::Text(self.committed_version().to_string()),
            Query::BufferText { buffer, start, end } => {
                let editor = self.editor.lock();
                let Some(buffer_id) = buffer_from_u64(buffer) else {
                    return self.reply(
                        client,
                        id,
                        QueryResult::Error("no such buffer".to_string()),
                    );
                };
                if !editor.buffer_visible_to(buffer_id, client) {
                    return self.reply(
                        client,
                        id,
                        QueryResult::Error("no such buffer".to_string()),
                    );
                }
                match editor.buffer(buffer_id) {
                    Ok(buffer) => {
                        let len = buffer.len();
                        let start = start.min(len);
                        let end = end.min(len).max(start);
                        QueryResult::Text(buffer.rope().slice(start..end).to_string())
                    }
                    Err(_) => QueryResult::Error("no such buffer".to_string()),
                }
            }
        };
        self.reply(client, id, result);
    }

    fn reply(&self, client: Option<ClientId>, id: u64, result: QueryResult) {
        self.send_to(client, ServerMessage::Reply { id, result });
    }

    /// Finish the eval that an interrupt unwound out of. Scheme's own
    /// `with-handler` does not see the VM interrupt, so the owner calls this
    /// before resuming the command loop.
    pub fn fail_interrupted_eval(&self, message: &str) {
        self.clear_load_paths();
        self.set_task_viewer(None);
        let active = self.eval_contexts.lock().pop();
        if let Some(context) = active {
            if !context.replied {
                self.reply(
                    context.request.client,
                    context.request.id,
                    QueryResult::Error(message.to_string()),
                );
            }
            self.requeue_pending_eval_events();
        } else if let Some(pending) = self.pending_eval.lock().pop_front() {
            self.reply(
                pending.request.client,
                pending.request.id,
                QueryResult::Error(message.to_string()),
            );
        }
    }

    /// Complete the eval whose token matches the active eval context.
    pub fn reply_eval(&self, token: u64, result: QueryResult) -> Result<(), String> {
        let request = {
            let mut contexts = self.eval_contexts.lock();
            let Some(context) = contexts.last_mut() else {
                return Err("no active eval context".to_string());
            };
            if context.token != token {
                return Err(format!("eval context token mismatch: {token}"));
            }
            if context.replied {
                return Ok(());
            }
            context.replied = true;
            context.request
        };
        self.reply(request.client, request.id, result);
        Ok(())
    }

    pub fn set_tui_only_quit(&self, enabled: bool) {
        self.tui_only_quit.store(enabled, Ordering::SeqCst);
    }

    pub fn try_quit(&self) -> Result<(), String> {
        if self.tui_only_quit.load(Ordering::SeqCst) {
            let cli_viewer = self.current_viewer().is_some_and(|client| {
                self.clients
                    .lock()
                    .get(&client)
                    .is_some_and(|state| state.role == ClientRole::Cli)
            });
            if cli_viewer || self.non_tui_scopes.load(Ordering::SeqCst) > 0 {
                return Err("quit is TUI-only".to_string());
            }
        }
        self.request_quit();
        Ok(())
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

    pub fn language_profile(&self, id: &str) -> Option<Arc<zako_lang::LanguageProfile>> {
        self.lang.lock().profile(id)
    }

    pub fn profile_for_buffer(
        &self,
        buffer: &zako_core::Buffer,
    ) -> Option<Arc<zako_lang::LanguageProfile>> {
        self.lang.lock().profile_for_buffer(buffer)
    }

    pub fn extensions(&self) -> &[Arc<dyn Extension>] {
        &self.extensions
    }

    pub fn extension_status(&self, name: &str) -> Option<String> {
        self.extensions
            .iter()
            .find(|extension| extension.name() == name)
            .and_then(|extension| extension.status())
    }

    /// Drain extension I/O and let each service update the model. This is an
    /// event-pump concern: `view` and `commit` stay I/O-free. Returns true when
    /// an extension changed the visible model.
    pub fn poll_extensions(&self) -> bool {
        let mut editor = self.editor.lock();
        let mut changed = false;
        for extension in self.extensions.iter() {
            changed |= extension.poll(&mut editor);
        }
        changed
    }

    /// Normalize the model before a frame is built. This is the only phase
    /// allowed to mutate the editor after update returned.
    pub fn finalize(&self) {
        let mut editor = self.editor.lock();
        self.finalize_locked(&mut editor);
    }

    fn finalize_locked(&self, editor: &mut Editor) {
        let selected = editor.selected_window_id();
        editor.ensure_point_visible(selected);
        self.lang.lock().refresh(editor);
    }

    /// Drain extension I/O and publish a frame. This is an event-pump concern,
    /// not a render concern: `view` and `commit` stay I/O-free.
    pub fn redisplay(&self) {
        self.poll_extensions();
        self.commit();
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
            zako_protocol::ReplyRoutes::new(),
            RenderSlot::new(),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            PathBuf::from("."),
            Default::default(),
        )
    }

    fn runtime_with_replies() -> (Arc<Runtime>, Receiver<ServerEnvelope>) {
        let editor = Arc::new(Mutex::new(Editor::new((80, 24))));
        let (_tx, mailbox) = crossbeam_channel::unbounded();
        let (replies, reply_rx) = crossbeam_channel::unbounded();
        let runtime = Runtime::new(
            editor,
            mailbox,
            replies,
            zako_protocol::ReplyRoutes::new(),
            RenderSlot::new(),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            PathBuf::from("."),
            Default::default(),
        );
        (runtime, reply_rx)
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

    fn detached_envelope() -> ServerEnvelope {
        ServerEnvelope {
            session: SessionId(0),
            body: ServerMessage::Detached,
        }
    }

    fn attached_envelope(client: ClientId) -> ServerEnvelope {
        ServerEnvelope {
            session: SessionId(0),
            body: ServerMessage::Attached {
                client,
                session: SessionId(0),
            },
        }
    }

    fn routed_runtime() -> (
        Arc<Runtime>,
        zako_protocol::ReplyRoutes,
        crossbeam_channel::Receiver<zako_protocol::RouteMessage>,
    ) {
        let editor = Arc::new(Mutex::new(Editor::new((80, 24))));
        let (_tx, mailbox) = crossbeam_channel::unbounded();
        let (replies, _reply_rx) = crossbeam_channel::unbounded();
        let routes = zako_protocol::ReplyRoutes::new();
        let (outbound, inbound) = crossbeam_channel::unbounded();
        routes.register(ClientId(1), outbound);
        let rt = Runtime::new(
            editor,
            mailbox,
            replies,
            routes.clone(),
            RenderSlot::new(),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            PathBuf::from("."),
            Default::default(),
        );
        (rt, routes, inbound)
    }

    #[test]
    fn begin_client_eval_requires_a_delivered_event_token() {
        let rt = runtime();
        assert!(rt.begin_client_eval(1).is_err());
    }

    fn eval_token(rt: &Runtime, client: ClientId, id: u64) -> u64 {
        let event = rt
            .handle_client(ClientEnvelope {
                session: SessionId(0),
                client: Some(client),
                body: ClientMessage::Eval {
                    id,
                    source: "1".to_string(),
                },
            })
            .expect("eval event");
        match event {
            InputEvent::Async { topic, payload } => {
                assert_eq!(topic, "zako-client/eval");
                rt.mark_eval_notified(payload.parse().expect("token"));
                payload.parse().expect("token")
            }
            other => panic!("unexpected event: {other:?}"),
        }
    }

    #[test]
    fn eval_before_attach_is_answered_without_queueing() {
        let (rt, reply_rx) = runtime_with_replies();
        rt.handle_client(ClientEnvelope {
            session: SessionId(0),
            client: Some(ClientId(1)),
            body: ClientMessage::Eval {
                id: 4,
                source: "(+ 1 2)".to_string(),
            },
        });
        assert!(rt.pending_eval.lock().is_empty());
        match reply_rx.try_recv().expect("eval reply").body {
            ServerMessage::Reply {
                id,
                result: QueryResult::Error(message),
            } => {
                assert_eq!(id, 4);
                assert!(message.contains("attach"));
            }
            other => panic!("unexpected reply: {other:?}"),
        }
    }

    #[test]
    fn quit_before_attach_is_rejected() {
        let rt = runtime();
        rt.handle_client(ClientEnvelope {
            session: SessionId(0),
            client: Some(ClientId(1)),
            body: ClientMessage::Quit,
        });
        assert!(!rt.is_quit());
    }

    #[test]
    fn a_second_attach_keeps_the_original_context() {
        let rt = runtime();
        attach(&rt, ClientId(1), ClientRole::Cli);
        let context = rt.clients.lock().get(&ClientId(1)).expect("state").context;
        let listed = rt.listed_buffer_ids().len();
        attach(&rt, ClientId(1), ClientRole::Cli);
        assert_eq!(
            rt.clients.lock().get(&ClientId(1)).expect("state").context,
            context
        );
        assert_eq!(rt.listed_buffer_ids().len(), listed);
    }

    #[test]
    fn interrupt_before_eval_start_answers_the_pending_request() {
        let editor = Arc::new(Mutex::new(Editor::new((80, 24))));
        let (_tx, mailbox) = crossbeam_channel::unbounded();
        let (replies, reply_rx) = crossbeam_channel::unbounded();
        let rt = Runtime::new(
            editor,
            mailbox,
            replies,
            zako_protocol::ReplyRoutes::new(),
            RenderSlot::new(),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            PathBuf::from("."),
            Default::default(),
        );
        attach(&rt, ClientId(1), ClientRole::Cli);
        while reply_rx.try_recv().is_ok() {}
        rt.handle_client(ClientEnvelope {
            session: SessionId(0),
            client: Some(ClientId(1)),
            body: ClientMessage::Eval {
                id: 7,
                source: "(+ 1 2)".to_string(),
            },
        });
        rt.fail_interrupted_eval("Interrupted by user");
        let envelope = reply_rx.try_recv().expect("interrupt reply");
        match envelope.body {
            ServerMessage::Reply {
                id,
                result: QueryResult::Error(message),
            } => {
                assert_eq!(id, 7);
                assert!(message.contains("Interrupted"));
            }
            _ => panic!("unexpected reply"),
        }
    }

    #[test]
    fn input_requires_an_attached_tui() {
        let rt = runtime();
        let event = rt.handle_client(ClientEnvelope {
            session: SessionId(0),
            client: Some(ClientId(9)),
            body: ClientMessage::Input(zako_core::InputEvent::Key(zako_core::KeyInput::press(
                "C-f",
            ))),
        });
        assert!(event.is_none());
    }

    #[test]
    fn a_rejected_tui_cannot_send_input() {
        let rt = runtime();
        attach(&rt, ClientId(1), ClientRole::Tui);
        attach(&rt, ClientId(2), ClientRole::Tui);
        let event = rt.handle_client(ClientEnvelope {
            session: SessionId(0),
            client: Some(ClientId(2)),
            body: ClientMessage::Input(zako_core::InputEvent::Key(zako_core::KeyInput::press(
                "C-f",
            ))),
        });
        assert!(event.is_none());
    }

    #[test]
    fn queued_evals_are_answered_in_arrival_order() {
        let editor = Arc::new(Mutex::new(Editor::new((80, 24))));
        let (_tx, mailbox) = crossbeam_channel::unbounded();
        let (replies, reply_rx) = crossbeam_channel::unbounded();
        let rt = Runtime::new(
            editor,
            mailbox,
            replies,
            zako_protocol::ReplyRoutes::new(),
            RenderSlot::new(),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            PathBuf::from("."),
            Default::default(),
        );
        attach(&rt, ClientId(1), ClientRole::Cli);
        attach(&rt, ClientId(2), ClientRole::Cli);
        let mut tokens = Vec::new();
        for (client, id) in [(1, 10), (2, 20)] {
            tokens.push(eval_token(&rt, ClientId(client), id));
        }
        for (token, text) in tokens.into_iter().zip(["first", "second"]) {
            assert!(rt.begin_client_eval(token).expect("eval context").is_some());
            rt.reply_eval(token, QueryResult::Text(text.to_string()))
                .expect("eval reply");
            rt.end_client_eval(token).expect("eval end");
        }
        let mut ids = Vec::new();
        while let Ok(envelope) = reply_rx.try_recv() {
            if let ServerMessage::Reply { id, .. } = envelope.body {
                ids.push(id);
            }
        }
        assert_eq!(ids, vec![10, 20]);
    }

    fn names(rt: &Runtime, ids: &[BufferId]) -> Vec<String> {
        let editor = rt.editor.lock();
        ids.iter()
            .map(|id| editor.buffer(*id).expect("buffer").name.clone())
            .collect()
    }

    #[test]
    fn private_context_buffers_are_hidden_from_listings() {
        let rt = runtime();
        attach(&rt, ClientId(1), ClientRole::Tui);
        attach(&rt, ClientId(2), ClientRole::Cli);
        let first = rt.clients.lock().get(&ClientId(1)).expect("state").context;
        let second = rt.clients.lock().get(&ClientId(2)).expect("state").context;

        let listed = names(&rt, &rt.listed_buffer_ids());
        assert_eq!(listed, vec!["*scratch*".to_string()]);
        {
            let editor = rt.editor.lock();
            assert!(editor.buffer_visible_to(first, Some(ClientId(1))));
            assert!(!editor.buffer_visible_to(first, Some(ClientId(2))));
            assert!(!editor.buffer_visible_to(first, None));
            assert!(editor.buffer_visible_to(second, Some(ClientId(2))));
            assert!(!editor.buffer_visible_to(second, Some(ClientId(1))));
        }

        rt.detach_client(ClientId(2));
        let listed = names(&rt, &rt.listed_buffer_ids());
        assert_eq!(listed, vec!["*scratch*".to_string()]);
        assert!(!rt.editor.lock().has_buffer(second));
        assert!(rt.editor.lock().has_buffer(first));
    }

    #[test]
    fn focus_buffer_rejects_a_private_context_outside_eval() {
        let rt = runtime();
        attach(&rt, ClientId(1), ClientRole::Tui);
        let context = rt.clients.lock().get(&ClientId(1)).expect("state").context;
        let highlighted = rt.editor.lock().selected_window().buffer();

        assert!(matches!(
            rt.focus_buffer(context),
            Err(zako_core::CoreError::NoSuchBuffer(_))
        ));
        assert_eq!(rt.editor.lock().selected_window().buffer(), highlighted);
        assert_eq!(rt.current_viewer(), None);
    }

    #[test]
    fn eval_context_switches_current_buffer_and_restores_it() {
        let rt = runtime();
        attach(&rt, ClientId(1), ClientRole::Tui);
        attach(&rt, ClientId(2), ClientRole::Cli);
        let original = rt.editor.lock().current_buffer_id();

        let token = eval_token(&rt, ClientId(2), 1);
        assert!(rt.begin_client_eval(token).expect("eval context").is_some());
        assert_eq!(rt.current_viewer(), Some(ClientId(2)));
        let context = rt.current_buffer_id();
        assert_ne!(context, original);
        assert_eq!(
            rt.editor.lock().buffer(context).expect("context").name,
            " *client-2*"
        );

        rt.end_client_eval(token).expect("eval end");
        assert_eq!(rt.current_viewer(), None);
        assert_eq!(rt.current_buffer_id(), original);
    }

    #[test]
    fn only_one_tui_client_is_attached() {
        let rt = runtime();
        attach(&rt, ClientId(1), ClientRole::Tui);
        attach(&rt, ClientId(2), ClientRole::Tui);

        assert_eq!(rt.client_role(Some(ClientId(1))), Some(ClientRole::Tui));
        assert_eq!(rt.client_role(Some(ClientId(2))), None);
    }

    #[test]
    fn tui_only_quit_rejects_cli_eval_but_allows_tui_input() {
        let rt = runtime();
        rt.set_tui_only_quit(true);
        attach(&rt, ClientId(1), ClientRole::Cli);
        let token = eval_token(&rt, ClientId(1), 1);
        assert!(rt.begin_client_eval(token).expect("eval context").is_some());
        assert_eq!(
            rt.try_quit().expect_err("cli eval must not quit"),
            "quit is TUI-only"
        );
        assert!(!rt.is_quit());
        rt.end_client_eval(token).expect("eval end");

        attach(&rt, ClientId(2), ClientRole::Tui);
        rt.try_quit().expect("direct quit remains allowed");
        assert!(rt.is_quit());
    }

    #[test]
    fn stale_detached_tui_does_not_reject_a_new_tui_attach() {
        let (rt, routes, _rx1) = routed_runtime();
        assert_eq!(
            routes.claim_role(ClientId(1), ClientRole::Tui, attached_envelope(ClientId(1))),
            zako_protocol::RoleClaim::Claimed
        );
        attach(&rt, ClientId(1), ClientRole::Tui);

        let (outbound, inbound) = crossbeam_channel::unbounded();
        routes.register(ClientId(2), outbound);
        routes.clear_role(ClientId(1));
        assert_eq!(
            routes.claim_role(ClientId(2), ClientRole::Tui, attached_envelope(ClientId(2))),
            zako_protocol::RoleClaim::Claimed
        );
        attach(&rt, ClientId(2), ClientRole::Tui);

        assert_eq!(rt.client_role(Some(ClientId(2))), Some(ClientRole::Tui));
        assert!(!rt.rejected.lock().contains(&ClientId(2)));
        assert!(matches!(
            inbound.try_recv(),
            Ok(zako_protocol::RouteMessage::Message(ServerEnvelope {
                body: ServerMessage::Attached {
                    client: ClientId(2),
                    ..
                },
                ..
            }))
        ));
        assert!(inbound.try_recv().is_err());

        rt.handle_client(ClientEnvelope {
            session: SessionId(0),
            client: Some(ClientId(1)),
            body: ClientMessage::Detach,
        });
        assert_eq!(rt.client_role(Some(ClientId(1))), None);
        assert_eq!(rt.client_role(Some(ClientId(2))), Some(ClientRole::Tui));
        assert_eq!(routes.role_of(ClientId(2)), Some(ClientRole::Tui));
    }

    #[test]
    fn closed_tui_without_owner_detach_does_not_block_a_new_tui() {
        let (rt, routes, _rx1) = routed_runtime();
        assert_eq!(
            routes.claim_role(ClientId(1), ClientRole::Tui, attached_envelope(ClientId(1))),
            zako_protocol::RoleClaim::Claimed
        );
        attach(&rt, ClientId(1), ClientRole::Tui);
        let (outbound, _rx2) = crossbeam_channel::unbounded();
        routes.register(ClientId(2), outbound);
        routes.remove(ClientId(1));
        assert_eq!(
            routes.claim_role(ClientId(2), ClientRole::Tui, attached_envelope(ClientId(2))),
            zako_protocol::RoleClaim::Claimed
        );
        attach(&rt, ClientId(2), ClientRole::Tui);
        assert_eq!(rt.client_role(Some(ClientId(2))), Some(ClientRole::Tui));
        assert!(!rt.rejected.lock().contains(&ClientId(2)));
    }

    #[test]
    fn owner_detach_after_reattach_preserves_the_new_claim_and_reply_order() {
        let (rt, routes, inbound) = routed_runtime();
        assert_eq!(
            routes.claim_role(ClientId(1), ClientRole::Tui, attached_envelope(ClientId(1))),
            zako_protocol::RoleClaim::Claimed
        );
        attach(&rt, ClientId(1), ClientRole::Tui);
        assert!(matches!(
            inbound.try_recv(),
            Ok(zako_protocol::RouteMessage::Message(ServerEnvelope {
                body: ServerMessage::Attached { .. },
                ..
            }))
        ));

        routes.clear_role(ClientId(1));
        assert!(routes.send(ClientId(1), detached_envelope()));
        assert_eq!(
            routes.claim_role(ClientId(1), ClientRole::Tui, attached_envelope(ClientId(1))),
            zako_protocol::RoleClaim::Claimed
        );

        rt.handle_client(ClientEnvelope {
            session: SessionId(0),
            client: Some(ClientId(1)),
            body: ClientMessage::Detach,
        });
        assert_eq!(rt.client_role(Some(ClientId(1))), None);
        assert_eq!(routes.role_of(ClientId(1)), Some(ClientRole::Tui));

        attach(&rt, ClientId(1), ClientRole::Tui);
        assert_eq!(rt.client_role(Some(ClientId(1))), Some(ClientRole::Tui));
        assert_eq!(routes.role_of(ClientId(1)), Some(ClientRole::Tui));

        let mut bodies = Vec::new();
        while let Ok(zako_protocol::RouteMessage::Message(envelope)) = inbound.try_recv() {
            bodies.push(envelope.body);
        }
        assert_eq!(
            bodies,
            vec![
                ServerMessage::Detached,
                ServerMessage::Attached {
                    client: ClientId(1),
                    session: SessionId(0),
                },
            ]
        );
    }

    #[test]
    fn non_tui_async_scope_rejects_quit_even_without_an_eval_viewer() {
        let rt = runtime();
        rt.set_tui_only_quit(true);
        rt.enter_non_tui_scope();
        assert_eq!(
            rt.try_quit().expect_err("async dispatch must not quit"),
            "quit is TUI-only"
        );
        assert!(!rt.is_quit());
        rt.leave_non_tui_scope();
        rt.try_quit().expect("TUI input path may still quit");
        assert!(rt.is_quit());
    }

    #[test]
    fn task_completion_event_scopes_visibility_to_its_owner() {
        let rt = runtime();
        attach(&rt, ClientId(1), ClientRole::Cli);
        attach(&rt, ClientId(2), ClientRole::Cli);
        let token = eval_token(&rt, ClientId(1), 1);
        assert!(rt.begin_client_eval(token).expect("eval").is_some());
        let (id, _task) = rt.start_task("sleep");
        rt.end_client_eval(token).expect("end eval");
        rt.finish_task(id, crate::task::TaskResult::Done);
        let posted = rt.async_rx.try_recv().expect("task done event");
        assert_eq!(posted.task_owner, Some(ClientId(1)));
        assert!(matches!(
            posted.event,
            InputEvent::Async { topic, .. } if topic == "zako-task/done"
        ));

        rt.set_task_viewer(Some(ClientId(2)));
        assert!(rt.task_list().is_empty());
        assert!(rt.take_task(id).is_none());
        rt.set_task_viewer(Some(ClientId(1)));
        assert_eq!(rt.task_list().len(), 1);
        assert_eq!(
            rt.take_task(id).map(|(_, result)| result),
            Some(crate::task::TaskResult::Done)
        );
        rt.set_task_viewer(Some(ClientId(2)));
        assert!(rt.task_list().is_empty());
    }

    #[test]
    fn reattaching_with_a_conflicting_role_keeps_the_original_attachment() {
        let (rt, reply_rx) = runtime_with_replies();
        attach(&rt, ClientId(1), ClientRole::Tui);
        attach(&rt, ClientId(2), ClientRole::Cli);
        let context = rt.clients.lock().get(&ClientId(2)).expect("state").context;
        while reply_rx.try_recv().is_ok() {}

        attach(&rt, ClientId(2), ClientRole::Tui);

        let envelope = reply_rx.try_recv().expect("reattach status");
        match envelope.body {
            ServerMessage::Status(message) => {
                assert!(message.contains("already attached"), "{message}")
            }
            other => panic!("unexpected reply: {other:?}"),
        }
        assert_eq!(rt.client_role(Some(ClientId(2))), Some(ClientRole::Cli));
        assert_eq!(
            rt.clients.lock().get(&ClientId(2)).expect("state").context,
            context
        );
        assert!(!rt.rejected.lock().contains(&ClientId(2)));
    }
}
