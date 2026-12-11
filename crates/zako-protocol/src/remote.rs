//! Blocking client over the local daemon transport.

use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crossbeam_channel::{Receiver, unbounded};
use parking_lot::Mutex;

use crate::transport::{self, Connection, read_frame, write_frame};
use crate::{
    Client, ClientEnvelope, ClientId, ClientMessage, ClientRole, InterruptFn, ServerEnvelope,
    ServerMessage, SessionId,
};

pub struct RemoteClient {
    session: SessionId,
    client: ClientId,
    writer: Mutex<Connection>,
    messages: Receiver<ServerMessage>,
    interrupt: InterruptFn,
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

        let first: ServerEnvelope = read_frame(&mut connection)?;
        let (session, client) = match first.body {
            ServerMessage::Attached { client, session } => (session, client),
            ServerMessage::Status(message) => {
                return Err(io::Error::other(message));
            }
            other => {
                return Err(io::Error::other(format!(
                    "unexpected handshake message: {other:?}"
                )));
            }
        };

        let reader = connection.try_clone()?;
        let (tx, messages) = unbounded();
        let stopped = Arc::new(AtomicBool::new(false));
        let reader_stopped = stopped.clone();
        std::thread::Builder::new()
            .name(format!("zako-client-{}", client.0))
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

        Ok(Arc::new(Self {
            session,
            client,
            writer: Mutex::new(connection),
            messages,
            interrupt,
            stopped,
        }))
    }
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
