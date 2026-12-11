//! Blocking client over the local daemon transport.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crossbeam_channel::{Receiver, RecvTimeoutError, unbounded};
use parking_lot::Mutex;

use crate::transport::{self, Connection, read_frame, write_frame};
use crate::{
    Client, ClientEnvelope, ClientId, ClientMessage, ClientRole, InterruptFn, ServerEnvelope,
    ServerMessage, SessionId,
};

/// How long the owner may take to answer an attach before the client gives up.
///
/// The owner also serves long evals, so a busy session must report that it is
/// busy instead of hanging the client forever.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(3);

/// How long a liveness probe waits for the listener.
const PROBE_TIMEOUT: Duration = Duration::from_secs(1);

pub struct RemoteClient {
    session: SessionId,
    client: ClientId,
    writer: Mutex<Connection>,
    messages: Receiver<ServerMessage>,
    interrupt: InterruptFn,
    stopped: Arc<AtomicBool>,
}

/// Frames read from the connection, plus the flag the client exposes as
/// `is_stopped`.
struct Reader {
    messages: Receiver<ServerMessage>,
    stopped: Arc<AtomicBool>,
}

impl RemoteClient {
    pub fn connect(
        endpoint: &str,
        role: ClientRole,
        cwd: PathBuf,
        name: String,
        interrupt: InterruptFn,
    ) -> io::Result<Arc<Self>> {
        let mut connection = transport::connect(endpoint)?;
        write_frame(
            &mut connection,
            &ClientEnvelope {
                session: SessionId(0),
                client: None,
                body: ClientMessage::Attach { role, cwd, name },
            },
        )?;

        let reader = spawn_reader(connection.try_clone()?)?;
        let (session, client) = match reader.messages.recv_timeout(HANDSHAKE_TIMEOUT) {
            Ok(ServerMessage::Attached { client, session }) => (session, client),
            Ok(ServerMessage::Status(message)) => return Err(io::Error::other(message)),
            Ok(other) => {
                return Err(io::Error::other(format!(
                    "unexpected handshake message: {other:?}"
                )));
            }
            Err(RecvTimeoutError::Timeout) => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!(
                        "daemon busy (owner did not answer in {}s)",
                        HANDSHAKE_TIMEOUT.as_secs()
                    ),
                ));
            }
            Err(RecvTimeoutError::Disconnected) => {
                return Err(io::Error::new(
                    io::ErrorKind::ConnectionAborted,
                    "daemon closed the connection during the handshake",
                ));
            }
        };

        Ok(Arc::new(Self {
            session,
            client,
            writer: Mutex::new(connection),
            messages: reader.messages,
            interrupt,
            stopped: reader.stopped,
        }))
    }
}

/// Ask the daemon at `endpoint` for its process id without attaching.
pub fn probe_daemon(endpoint: &str) -> io::Result<u32> {
    let mut connection = transport::connect(endpoint)?;
    write_frame(
        &mut connection,
        &ClientEnvelope {
            session: SessionId(0),
            client: None,
            body: ClientMessage::Probe,
        },
    )?;

    let reader = spawn_reader(connection.try_clone()?)?;
    match reader.messages.recv_timeout(PROBE_TIMEOUT) {
        Ok(ServerMessage::Pong { pid }) => Ok(pid),
        Ok(other) => Err(io::Error::other(format!(
            "unexpected probe reply: {other:?}"
        ))),
        Err(RecvTimeoutError::Timeout) => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            "daemon did not answer a liveness probe",
        )),
        Err(RecvTimeoutError::Disconnected) => Err(io::Error::new(
            io::ErrorKind::ConnectionAborted,
            "daemon closed the connection during the probe",
        )),
    }
}

fn spawn_reader(reader: Connection) -> io::Result<Reader> {
    let (tx, messages) = unbounded();
    let stopped = Arc::new(AtomicBool::new(false));
    let reader_stopped = stopped.clone();
    std::thread::Builder::new()
        .name("zako-client".to_string())
        .spawn(move || {
            let mut reader = reader;
            while let Ok(envelope) = read_frame::<_, ServerEnvelope>(&mut reader) {
                if tx.send(envelope.body).is_err() {
                    break;
                }
            }
            reader_stopped.store(true, Ordering::SeqCst);
        })
        .map_err(io::Error::other)?;
    Ok(Reader { messages, stopped })
}

impl Client for RemoteClient {
    fn send(&self, message: ClientMessage) {
        let envelope = ClientEnvelope {
            session: self.session,
            client: Some(self.client),
            body: message,
        };
        let mut writer = self.writer.lock();
        if write_frame(&mut *writer, &envelope).is_err() {
            self.stopped.store(true, Ordering::SeqCst);
        }
    }

    fn recv_timeout(&self, timeout: Duration) -> Option<ServerMessage> {
        self.messages.recv_timeout(timeout).ok()
    }

    fn interrupt(&self) {
        self.send(ClientMessage::Interrupt);
        (self.interrupt)();
    }

    fn quit(&self) {
        self.send(ClientMessage::Quit);
        self.stopped.store(true, Ordering::SeqCst);
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }
}
