//! Single-session local daemon: one Editor/Engine, many clients.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

const QUIT_GRACE: Duration = Duration::from_secs(3);

use crossbeam_channel::{Sender, unbounded};
use parking_lot::Mutex;
use zako_core::ClientId;
use zako_core::Editor;
use zako_lisp::{OwnerOptions, OwnerSession};
use zako_protocol::transport::{
    Connection, DEFAULT_INFLIGHT_BYTES, DEFAULT_MAX_CONNECTIONS, DEFAULT_READ_TIMEOUT, FrameBudget,
    Listener, is_frame_too_large, read_frame_with_timeout, write_frame,
};
use zako_protocol::{
    ClientEnvelope, ClientMessage, ClientRole, QueryResult, ReplyRoutes, RoleClaim, RouteMessage,
    ServerEnvelope, ServerMessage, SessionId, probe_daemon,
};
use zako_render::RenderSlot;

pub fn run(core_dir: Option<PathBuf>) -> Result<(), String> {
    zako_platform::prepare_steel_home().map_err(|error| format!("STEEL_HOME: {error}"))?;
    let endpoint =
        zako_platform::prepare_endpoint().map_err(|error| format!("endpoint: {error}"))?;

    // Bind before the editor exists so a second daemon is refused immediately,
    // and before the endpoint is announced so the refusal message is the only
    // thing that reaches the log.
    let listener = Listener::bind(&endpoint).map_err(|error| bind_error(&endpoint, error))?;

    let editor = Arc::new(Mutex::new(Editor::new((80, 24))));
    let owner = zako_lisp::start(
        editor,
        OwnerOptions {
            core_dir,
            init_file: Some(zako_platform::init_file()),
            load_init: true,
            run_startup: true,
            cwd: None,
            extensions: crate::extensions(),
            tui_only_quit: true,
        },
    )?;
    let OwnerSession {
        requests,
        replies,
        reply_routes: routes,
        render,
        waiting,
        quit,
        interrupt,
        handle,
    } = owner;
    // The daemon has no in-process client: replies go through per-client
    // routes, so dropping the fallback receiver prevents dead-client replies
    // from accumulating.
    drop(replies);

    let bound = listener.local_endpoint().unwrap_or(endpoint);
    eprintln!("zako daemon listening on {bound}");

    spawn_frame_publisher(render, routes.clone());
    spawn_owner_watch(handle);

    let limits = Limits::from_env();
    let clients = Clients {
        requests,
        routes,
        waiting,
        quit,
        interrupt,
        quit_watchdog: Arc::new(AtomicBool::new(false)),
        connections: ActiveConnections::default(),
        max_connections: limits.max_connections,
        read_timeout: limits.read_timeout,
        budget: FrameBudget::new(limits.inflight_bytes),
    };
    let next_client = AtomicU64::new(1);
    loop {
        let connection = match listener.accept() {
            Ok(connection) => connection,
            Err(error) => {
                eprintln!("zako daemon accept: {error}");
                std::thread::sleep(Duration::from_millis(100));
                continue;
            }
        };
        let Some(guard) = clients.connections.acquire(clients.max_connections) else {
            connection.shutdown();
            continue;
        };
        let id = ClientId(next_client.fetch_add(1, Ordering::SeqCst));
        clients.install(id, connection, guard);
    }
}

struct Limits {
    read_timeout: Option<Duration>,
    max_connections: usize,
    inflight_bytes: usize,
}

impl Limits {
    fn from_env() -> Self {
        let read_timeout = match std::env::var("ZAKO_TRANSPORT_READ_TIMEOUT_MS") {
            Ok(value) => match value.parse::<u64>() {
                Ok(0) => None,
                Ok(ms) => Some(Duration::from_millis(ms)),
                Err(_) => Some(DEFAULT_READ_TIMEOUT),
            },
            Err(_) => Some(DEFAULT_READ_TIMEOUT),
        };
        let max_connections = env_positive("ZAKO_MAX_CONNECTIONS", DEFAULT_MAX_CONNECTIONS);
        let inflight_bytes = env_positive("ZAKO_MAX_INFLIGHT_BYTES", DEFAULT_INFLIGHT_BYTES);
        Self {
            read_timeout,
            max_connections,
            inflight_bytes,
        }
    }
}

fn env_positive(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0)
        .unwrap_or(default)
}

#[derive(Clone, Default)]
struct ActiveConnections(Arc<AtomicUsize>);

struct ConnectionGuard(Arc<AtomicUsize>);

impl ActiveConnections {
    fn acquire(&self, max: usize) -> Option<ConnectionGuard> {
        let mut current = self.0.load(Ordering::SeqCst);
        loop {
            if current >= max {
                return None;
            }
            match self.0.compare_exchange_weak(
                current,
                current + 1,
                Ordering::SeqCst,
                Ordering::SeqCst,
            ) {
                Ok(_) => return Some(ConnectionGuard(self.0.clone())),
                Err(actual) => current = actual,
            }
        }
    }
}

impl Drop for ConnectionGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Turn a bind failure into the reason the user can act on.
fn bind_error(endpoint: &str, error: io::Error) -> String {
    if error.kind() != io::ErrorKind::AddrInUse {
        return format!("listen {endpoint}: {error}");
    }
    match probe_daemon(endpoint) {
        Ok(pid) => format!("daemon already running (pid {pid}) on {endpoint}"),
        Err(_) => format!("endpoint {endpoint} is already in use: {error}"),
    }
}

/// Per-client plumbing shared by every accepted connection.
struct Clients {
    requests: Sender<ClientEnvelope>,
    routes: ReplyRoutes,
    waiting: Arc<AtomicBool>,
    quit: Arc<AtomicBool>,
    interrupt: zako_lisp::InterruptFn,
    quit_watchdog: Arc<AtomicBool>,
    connections: ActiveConnections,
    max_connections: usize,
    read_timeout: Option<Duration>,
    budget: FrameBudget,
}

impl Clients {
    fn install(&self, id: ClientId, connection: Connection, guard: ConnectionGuard) {
        let writer = match connection.try_clone() {
            Ok(writer) => writer,
            Err(error) => {
                eprintln!("zako daemon clone: {error}");
                return;
            }
        };
        let (outbound, inbound) = unbounded();
        self.routes.register(id, outbound.clone());

        let writer_routes = self.routes.clone();
        std::thread::Builder::new()
            .name(format!("zako-writer-{}", id.0))
            .spawn(move || {
                let mut writer = writer;
                while let Ok(route_message) = inbound.recv() {
                    match route_message {
                        RouteMessage::Message(message) => {
                            if let Err(error) = write_frame(&mut writer, &message) {
                                if is_frame_too_large(&error)
                                    && let Some(replacement) = rejected_reply(&message, &error)
                                {
                                    let _ = write_frame(&mut writer, &replacement);
                                }
                                eprintln!("zako daemon writer {}: {error}", id.0);
                                break;
                            }
                        }
                        RouteMessage::Close => break,
                    }
                }
                writer_routes.remove(id);
                writer.shutdown();
            })
            .expect("spawn daemon writer");

        let requests = self.requests.clone();
        let routes = self.routes.clone();
        let waiting = self.waiting.clone();
        let quit = self.quit.clone();
        let interrupt = self.interrupt.clone();
        let quit_watchdog = self.quit_watchdog.clone();
        let read_timeout = self.read_timeout;
        let budget = self.budget.clone();
        std::thread::Builder::new()
            .name(format!("zako-reader-{}", id.0))
            .spawn(move || {
                let _guard = guard;
                let mut reader = connection;
                while let Ok(envelope) = read_frame_with_timeout::<_, ClientEnvelope>(
                    &mut reader,
                    read_timeout,
                    Some(&budget),
                ) {
                    // Answered here, not by the owner, so liveness still
                    // holds while a long command owns the session.
                    if matches!(&envelope.body, ClientMessage::Probe) {
                        let _ = outbound.send(RouteMessage::Message(ServerEnvelope {
                            session: SessionId(0),
                            body: ServerMessage::Pong {
                                pid: std::process::id(),
                            },
                        }));
                        continue;
                    }
                    match handle_reader_message(
                        &routes,
                        &waiting,
                        &quit,
                        interrupt.as_ref(),
                        id,
                        &envelope.body,
                    ) {
                        ReaderAction::Forward => {}
                        ReaderAction::Detach => {
                            let _ = outbound.send(RouteMessage::Message(ServerEnvelope {
                                session: SessionId(0),
                                body: ServerMessage::Detached,
                            }));
                        }
                        ReaderAction::Drop => continue,
                        ReaderAction::Status(message) => {
                            let _ = outbound.send(RouteMessage::Message(status_envelope(message)));
                            continue;
                        }
                        ReaderAction::Reject(message) => {
                            let _ = outbound.send(RouteMessage::Message(status_envelope(message)));
                            let _ = outbound.send(RouteMessage::Close);
                            break;
                        }
                        ReaderAction::Quit => {
                            start_quit_watchdog(&quit_watchdog);
                        }
                    }
                    let envelope = ClientEnvelope {
                        session: SessionId(0),
                        client: Some(id),
                        body: envelope.body,
                    };
                    if requests.send(envelope).is_err() {
                        break;
                    }
                }
                routes.clear_role(id);
                let _ = requests.send(ClientEnvelope {
                    session: SessionId(0),
                    client: Some(id),
                    body: ClientMessage::Detach,
                });
                routes.remove(id);
            })
            .expect("spawn daemon reader");
    }
}

#[derive(Debug, PartialEq, Eq)]
enum ReaderAction {
    Forward,
    Detach,
    Drop,
    Status(String),
    Reject(String),
    Quit,
}

fn status_envelope(message: String) -> ServerEnvelope {
    ServerEnvelope {
        session: SessionId(0),
        body: ServerMessage::Status(message),
    }
}

fn handle_reader_message(
    routes: &ReplyRoutes,
    waiting: &AtomicBool,
    quit: &AtomicBool,
    interrupt: &dyn Fn(),
    id: ClientId,
    body: &ClientMessage,
) -> ReaderAction {
    match body {
        ClientMessage::Attach { role, .. } => {
            let attached = ServerEnvelope {
                session: SessionId(0),
                body: ServerMessage::Attached {
                    client: id,
                    session: SessionId(0),
                },
            };
            match routes.claim_role(id, *role, attached) {
                RoleClaim::Claimed | RoleClaim::AlreadyClaimed => ReaderAction::Forward,
                RoleClaim::Unavailable => ReaderAction::Drop,
                RoleClaim::TuiConflict => {
                    ReaderAction::Reject("only one TUI client is allowed".to_string())
                }
            }
        }
        // Mirror the in-process client: only interrupt while
        // the owner is busy. An idle owner handles C-g as a key.
        ClientMessage::Interrupt => {
            if routes.role_of(id).is_none() {
                return ReaderAction::Status("attach before interrupting".to_string());
            }
            if !waiting.load(Ordering::SeqCst) {
                interrupt();
            }
            ReaderAction::Drop
        }
        ClientMessage::Detach => {
            routes.clear_role(id);
            ReaderAction::Detach
        }
        // A TUI quit must unblock a spinning eval: the owner
        // cannot read its mailbox while Scheme is running.
        ClientMessage::Quit if routes.role_of(id) == Some(ClientRole::Tui) => {
            quit.store(true, Ordering::SeqCst);
            interrupt();
            ReaderAction::Quit
        }
        _ => ReaderAction::Forward,
    }
}

fn start_quit_watchdog(started: &AtomicBool) {
    if started.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::Builder::new()
        .name("zako-quit-watch".to_string())
        .spawn(|| {
            std::thread::sleep(QUIT_GRACE);
            std::process::exit(0);
        })
        .expect("spawn quit watchdog");
}

/// Replace an oversized reply with a protocol error the client can display.
///
/// `write_frame` rejects by length before writing, so the connection is still
/// clean and the replacement reaches the client instead of an unexplained EOF.
fn rejected_reply(message: &ServerEnvelope, error: &io::Error) -> Option<ServerEnvelope> {
    let ServerMessage::Reply { id, .. } = &message.body else {
        return None;
    };
    Some(ServerEnvelope {
        session: message.session,
        body: ServerMessage::Reply {
            id: *id,
            result: QueryResult::Error(format!("reply is too large for the transport: {error}")),
        },
    })
}

fn spawn_owner_watch(handle: std::thread::JoinHandle<Result<(), String>>) {
    std::thread::Builder::new()
        .name("zako-owner-watch".to_string())
        .spawn(move || {
            let failure = match handle.join() {
                Ok(Ok(())) => None,
                Ok(Err(error)) => Some(error),
                Err(_) => Some("owner thread panicked".to_string()),
            };
            match failure {
                // The session is the daemon's only job: without an owner there
                // is nothing left to serve, and attached clients would wait for
                // replies that never come.
                None => std::process::exit(0),
                Some(error) => {
                    eprintln!("zako daemon owner: {error}");
                    std::process::exit(1);
                }
            }
        })
        .expect("spawn owner watch");
}

fn spawn_frame_publisher(render: Arc<RenderSlot>, routes: ReplyRoutes) {
    std::thread::Builder::new()
        .name("zako-frames".to_string())
        .spawn(move || {
            loop {
                render.wait_timeout(Duration::from_millis(50));
                if render.is_quit() {
                    // The session is the daemon's only job. Exiting closes every
                    // client connection, so attached TUIs and CLIs see EOF and
                    // stop instead of waiting for frames that never come.
                    std::process::exit(0);
                }
                let Some(frame) = render.take() else {
                    continue;
                };
                routes.send_to_tui(ServerEnvelope {
                    session: SessionId(0),
                    body: ServerMessage::Frame(frame),
                });
            }
        })
        .expect("spawn frame publisher");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn tui_route() -> (ReplyRoutes, ClientId) {
        let routes = ReplyRoutes::new();
        let (sender, _receiver) = unbounded();
        let id = ClientId(7);
        routes.register(id, sender);
        routes.set_role(id, ClientRole::Tui);
        (routes, id)
    }

    #[test]
    fn tui_quit_interrupts_even_while_the_owner_is_waiting() {
        let (routes, id) = tui_route();
        let waiting = AtomicBool::new(true);
        let quit = AtomicBool::new(false);
        let calls = AtomicUsize::new(0);
        let interrupt = || {
            calls.fetch_add(1, Ordering::SeqCst);
        };

        let action = handle_reader_message(
            &routes,
            &waiting,
            &quit,
            &interrupt,
            id,
            &ClientMessage::Quit,
        );

        assert_eq!(action, ReaderAction::Quit);
        assert!(quit.load(Ordering::SeqCst));
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn detach_before_quit_clears_the_reader_role() {
        let (routes, id) = tui_route();
        let waiting = AtomicBool::new(true);
        let quit = AtomicBool::new(false);
        let calls = AtomicUsize::new(0);
        let interrupt = || {
            calls.fetch_add(1, Ordering::SeqCst);
        };

        assert_eq!(
            handle_reader_message(
                &routes,
                &waiting,
                &quit,
                &interrupt,
                id,
                &ClientMessage::Detach,
            ),
            ReaderAction::Detach
        );
        assert_eq!(routes.role_of(id), None);
        assert_eq!(
            handle_reader_message(
                &routes,
                &waiting,
                &quit,
                &interrupt,
                id,
                &ClientMessage::Quit,
            ),
            ReaderAction::Forward
        );
        assert!(!quit.load(Ordering::SeqCst));
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn unattached_interrupt_reports_a_status() {
        let routes = ReplyRoutes::new();
        let (sender, _receiver) = unbounded();
        let id = ClientId(3);
        routes.register(id, sender);
        let waiting = AtomicBool::new(true);
        let quit = AtomicBool::new(false);
        let calls = AtomicUsize::new(0);
        let interrupt = || {
            calls.fetch_add(1, Ordering::SeqCst);
        };

        let action = handle_reader_message(
            &routes,
            &waiting,
            &quit,
            &interrupt,
            id,
            &ClientMessage::Interrupt,
        );

        assert_eq!(
            action,
            ReaderAction::Status("attach before interrupting".to_string())
        );
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn attach_claims_the_role_and_rejects_a_second_tui() {
        let routes = ReplyRoutes::new();
        let (first_tx, first_rx) = unbounded();
        let (second_tx, _second_rx) = unbounded();
        routes.register(ClientId(1), first_tx);
        routes.register(ClientId(2), second_tx);
        let waiting = AtomicBool::new(false);
        let quit = AtomicBool::new(false);
        let interrupt = || {};
        let attach = |role| ClientMessage::Attach {
            role,
            cwd: PathBuf::from("."),
            name: "test".to_string(),
        };

        assert_eq!(
            handle_reader_message(
                &routes,
                &waiting,
                &quit,
                &interrupt,
                ClientId(1),
                &attach(ClientRole::Tui),
            ),
            ReaderAction::Forward
        );
        assert_eq!(routes.role_of(ClientId(1)), Some(ClientRole::Tui));
        assert!(matches!(
            first_rx.try_recv(),
            Ok(RouteMessage::Message(ServerEnvelope {
                body: ServerMessage::Attached { .. },
                ..
            }))
        ));
        assert_eq!(
            handle_reader_message(
                &routes,
                &waiting,
                &quit,
                &interrupt,
                ClientId(2),
                &attach(ClientRole::Tui),
            ),
            ReaderAction::Reject("only one TUI client is allowed".to_string())
        );
        assert_eq!(routes.role_of(ClientId(2)), None);
    }
}
