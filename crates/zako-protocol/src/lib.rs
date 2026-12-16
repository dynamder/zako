//! Client/server messages shared by the in-process transport and the daemon.
//!
//! Everything here is plain data and `serde`-serializable, even though the
//! in-process transport never actually serializes it. That constraint keeps the
//! socket transport a drop-in replacement instead of a second protocol.
//!
//! Messages carry a session id from day one. The current runtime owns a single
//! session, so it is always `SessionId(0)`; multi-session routing only fills in
//! the field.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::Sender;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
pub use zako_core::ClientId;
use zako_core::InputEvent;
use zako_render::FrameDisplay;

pub mod local;
pub mod remote;
pub mod transport;

pub use local::LocalClient;
pub use remote::{RemoteClient, probe_daemon};

pub type InterruptFn = Arc<dyn Fn() + Send + Sync>;

/// The application version: `--version`, the startup banner and
/// `--query version` all read this one constant.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Per-client reply routes shared by the daemon transport and the owner.
///
/// The transport registers a sender when a connection is accepted. The reader
/// owns role claims and releases: it claims a role on `Attach` (atomically
/// rejecting a second TUI and sending `Attached`), and releases it on `Detach`.
/// The runtime's client map tracks context buffers and attachment state for the
/// owner thread, and defers to the route role for routed clients.
#[derive(Clone, Default)]
pub struct ReplyRoutes {
    clients: Arc<Mutex<HashMap<ClientId, Route>>>,
}

/// Inter-thread payload of a client route.
///
/// `Close` is transport control rather than a wire message: the connection
/// writer shuts the socket down instead of serializing it, which is how a
/// rejected client is prevented from becoming a connection that silently
/// swallows later requests.
#[derive(Clone, Debug)]
pub enum RouteMessage {
    Message(ServerEnvelope),
    Close,
}

#[derive(Clone)]
struct Route {
    sender: Sender<RouteMessage>,
    role: Option<ClientRole>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoleClaim {
    Claimed,
    AlreadyClaimed,
    TuiConflict,
    Unavailable,
}

impl ReplyRoutes {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, client: ClientId, sender: Sender<RouteMessage>) {
        self.clients
            .lock()
            .insert(client, Route { sender, role: None });
    }

    pub fn set_role(&self, client: ClientId, role: ClientRole) {
        if let Some(route) = self.clients.lock().get_mut(&client) {
            route.role = Some(role);
        }
    }

    /// Claim an unset role for `client` and send the handshake reply before
    /// the role becomes visible to other senders, so frames cannot overtake it.
    pub fn claim_role(
        &self,
        client: ClientId,
        role: ClientRole,
        attached: ServerEnvelope,
    ) -> RoleClaim {
        let mut clients = self.clients.lock();
        let Some(route) = clients.get(&client) else {
            return RoleClaim::Unavailable;
        };
        if route.role.is_some() {
            return RoleClaim::AlreadyClaimed;
        }
        if role == ClientRole::Tui
            && clients
                .values()
                .any(|route| route.role == Some(ClientRole::Tui))
        {
            return RoleClaim::TuiConflict;
        }
        let route = clients.get_mut(&client).expect("route checked above");
        route.role = Some(role);
        if route.sender.send(RouteMessage::Message(attached)).is_ok() {
            RoleClaim::Claimed
        } else {
            route.role = None;
            RoleClaim::Unavailable
        }
    }

    /// The attached role of `client`, or `None` before `Attach` and after
    /// `Detach`.
    pub fn role_of(&self, client: ClientId) -> Option<ClientRole> {
        self.role_state(client).flatten()
    }

    /// Distinguishes an absent route (`None`) from a registered connection
    /// without a role (`Some(None)`) and an attached role (`Some(Some(role))`).
    pub fn role_state(&self, client: ClientId) -> Option<Option<ClientRole>> {
        self.clients.lock().get(&client).map(|route| route.role)
    }

    pub fn clear_role(&self, client: ClientId) {
        if let Some(route) = self.clients.lock().get_mut(&client) {
            route.role = None;
        }
    }

    /// Ask the connection writer to close `client`. Returns `false` when the
    /// connection has no route (in-process clients).
    pub fn close(&self, client: ClientId) -> bool {
        let sender = self
            .clients
            .lock()
            .get(&client)
            .map(|route| route.sender.clone());
        sender.is_some_and(|sender| sender.send(RouteMessage::Close).is_ok())
    }

    pub fn remove(&self, client: ClientId) {
        self.clients.lock().remove(&client);
    }

    /// Returns `false` when the client has no route (in-process clients use
    /// the shared reply channel instead).
    pub fn send(&self, client: ClientId, message: ServerEnvelope) -> bool {
        let sender = self
            .clients
            .lock()
            .get(&client)
            .map(|route| route.sender.clone());
        sender.is_some_and(|sender| sender.send(RouteMessage::Message(message)).is_ok())
    }

    pub fn send_to_tui(&self, message: ServerEnvelope) -> bool {
        let sender = self
            .clients
            .lock()
            .values()
            .find(|route| route.role == Some(ClientRole::Tui))
            .map(|route| route.sender.clone());
        sender.is_some_and(|sender| sender.send(RouteMessage::Message(message)).is_ok())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClientRole {
    Tui,
    Cli,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Query {
    /// Build a frame from the committed model; never mutates it.
    Frame,
    /// Monotonic counter of the last committed snapshot; not the app version.
    SnapshotVersion,
    /// Text slice of a buffer, addressed by its opaque id.
    BufferText {
        buffer: u64,
        start: usize,
        end: usize,
    },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum QueryResult {
    Text(String),
    Frame(Arc<FrameDisplay>),
    Error(String),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClientMessage {
    /// First message on a connection. The daemon assigns the client id.
    Attach {
        role: ClientRole,
        cwd: PathBuf,
        name: String,
    },
    Input(InputEvent),
    Query {
        id: u64,
        query: Query,
    },
    Eval {
        id: u64,
        source: String,
    },
    Interrupt,
    /// Liveness check answered by the daemon listener, never by the owner, so
    /// it still works while a long command owns the thread.
    Probe,
    /// Close this connection without stopping the session.
    Detach,
    /// Stop the whole session. Only the TUI/owner should send this.
    Quit,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ServerMessage {
    Attached {
        client: ClientId,
        session: SessionId,
    },
    Frame(Arc<FrameDisplay>),
    Reply {
        id: u64,
        result: QueryResult,
    },
    Status(String),
    /// Answer to [`ClientMessage::Probe`]: the daemon's process id.
    Pong {
        pid: u32,
    },
    Detached,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClientEnvelope {
    pub session: SessionId,
    pub client: Option<ClientId>,
    pub body: ClientMessage,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ServerEnvelope {
    pub session: SessionId,
    pub body: ServerMessage,
}

/// What a frontend needs from a session. TUI and CLI only speak this trait;
/// they never touch the editor or the Scheme engine.
pub trait Client: Send + Sync {
    fn send(&self, message: ClientMessage);
    /// Returns `None` when the timeout elapses or the session is gone.
    fn recv_timeout(&self, timeout: Duration) -> Option<ServerMessage>;
    /// Abort a running command. Idle sessions must not be interrupted.
    fn interrupt(&self);
    /// Close this client without stopping the session.
    fn detach(&self) {
        self.send(ClientMessage::Detach);
    }
    /// Ask the session to quit; the frontend still owns terminal cleanup.
    fn quit(&self);
    /// True once the session has published its final quit.
    fn is_stopped(&self) -> bool;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip<T>(value: &T) -> T
    where
        T: Serialize + for<'de> Deserialize<'de>,
    {
        let json = serde_json::to_string(value).expect("serialize");
        serde_json::from_str(&json).expect("deserialize")
    }

    #[test]
    fn client_messages_round_trip() {
        let messages = [
            ClientEnvelope {
                session: SessionId(0),
                client: None,
                body: ClientMessage::Attach {
                    role: ClientRole::Cli,
                    cwd: PathBuf::from("D:/ws"),
                    name: "ai".to_string(),
                },
            },
            ClientEnvelope {
                session: SessionId(0),
                client: Some(ClientId(1)),
                body: ClientMessage::Input(InputEvent::Key(zako_core::KeyInput::press("C-x"))),
            },
            ClientEnvelope {
                session: SessionId(0),
                client: Some(ClientId(1)),
                body: ClientMessage::Query {
                    id: 7,
                    query: Query::Frame,
                },
            },
            ClientEnvelope {
                session: SessionId(0),
                client: Some(ClientId(1)),
                body: ClientMessage::Eval {
                    id: 8,
                    source: "(+ 1 2)".to_string(),
                },
            },
            ClientEnvelope {
                session: SessionId(0),
                client: Some(ClientId(1)),
                body: ClientMessage::Detach,
            },
            ClientEnvelope {
                session: SessionId(0),
                client: Some(ClientId(1)),
                body: ClientMessage::Quit,
            },
        ];
        for message in messages {
            assert_eq!(round_trip(&message), message);
        }
    }

    #[test]
    fn server_frames_round_trip() {
        let frame = Arc::new(FrameDisplay::empty((4, 2)));
        let envelope = ServerEnvelope {
            session: SessionId(0),
            body: ServerMessage::Frame(frame.clone()),
        };
        let back = round_trip(&envelope);
        assert_eq!(back.body, ServerMessage::Frame(frame));
    }

    #[test]
    fn reply_routes_target_only_the_tui() {
        let routes = ReplyRoutes::new();
        let (cli_tx, cli_rx) = crossbeam_channel::unbounded();
        let (tui_tx, tui_rx) = crossbeam_channel::unbounded();
        routes.register(ClientId(1), cli_tx);
        routes.register(ClientId(2), tui_tx);
        routes.set_role(ClientId(1), ClientRole::Cli);

        let status = || ServerEnvelope {
            session: SessionId(0),
            body: ServerMessage::Status("hello".to_string()),
        };
        assert!(!routes.send_to_tui(status()));
        routes.set_role(ClientId(2), ClientRole::Tui);
        assert!(routes.send_to_tui(status()));
        assert!(tui_rx.try_recv().is_ok());
        assert!(cli_rx.try_recv().is_err());
        assert!(routes.send(ClientId(1), status()));
        assert!(cli_rx.try_recv().is_ok());

        routes.remove(ClientId(2));
        assert!(!routes.send_to_tui(status()));
    }

    #[test]
    fn routing_tracks_roles_and_closes_the_connection() {
        let routes = ReplyRoutes::new();
        let (tx, rx) = crossbeam_channel::unbounded();
        routes.register(ClientId(1), tx);
        assert_eq!(routes.role_of(ClientId(1)), None);

        routes.set_role(ClientId(1), ClientRole::Tui);
        assert_eq!(routes.role_of(ClientId(1)), Some(ClientRole::Tui));
        routes.clear_role(ClientId(1));
        assert_eq!(routes.role_of(ClientId(1)), None);

        assert!(routes.close(ClientId(1)));
        assert!(matches!(rx.try_recv(), Ok(RouteMessage::Close)));
        assert!(!routes.close(ClientId(2)));

        let (tx, rx) = crossbeam_channel::unbounded();
        routes.register(ClientId(2), tx);
        assert!(routes.send(ClientId(2), status_message()));
        assert!(matches!(
            rx.try_recv(),
            Ok(RouteMessage::Message(ServerEnvelope {
                body: ServerMessage::Status(_),
                ..
            }))
        ));
        assert!(!routes.send(ClientId(3), status_message()));
    }

    #[test]
    fn claim_role_sends_the_handshake_and_rejects_a_second_tui() {
        let routes = ReplyRoutes::new();
        let (tui_tx, tui_rx) = crossbeam_channel::unbounded();
        let (cli_tx, _cli_rx) = crossbeam_channel::unbounded();
        routes.register(ClientId(1), tui_tx);
        routes.register(ClientId(2), cli_tx);
        let attached = || ServerEnvelope {
            session: SessionId(0),
            body: ServerMessage::Attached {
                client: ClientId(1),
                session: SessionId(0),
            },
        };

        assert_eq!(
            routes.claim_role(ClientId(1), ClientRole::Tui, attached()),
            RoleClaim::Claimed
        );
        assert_eq!(routes.role_of(ClientId(1)), Some(ClientRole::Tui));
        assert!(matches!(
            tui_rx.try_recv(),
            Ok(RouteMessage::Message(ServerEnvelope {
                body: ServerMessage::Attached { .. },
                ..
            }))
        ));
        assert_eq!(
            routes.claim_role(ClientId(1), ClientRole::Cli, attached()),
            RoleClaim::AlreadyClaimed
        );
        assert_eq!(
            routes.claim_role(ClientId(2), ClientRole::Tui, attached()),
            RoleClaim::TuiConflict
        );
        assert_eq!(
            routes.claim_role(ClientId(3), ClientRole::Cli, attached()),
            RoleClaim::Unavailable
        );
    }

    fn status_message() -> ServerEnvelope {
        ServerEnvelope {
            session: SessionId(0),
            body: ServerMessage::Status("hello".to_string()),
        }
    }
}
