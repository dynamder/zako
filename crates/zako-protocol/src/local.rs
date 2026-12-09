//! In-process transport. A daemon client will implement the same trait over a
//! socket; the frontends do not know which one they have.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender};
use zako_render::RenderSlot;

use crate::{
    Client, ClientEnvelope, ClientId, ClientMessage, InterruptFn, ServerEnvelope, ServerMessage,
    SessionId,
};

pub struct LocalClient {
    session: SessionId,
    client: Option<ClientId>,
    requests: Sender<ClientEnvelope>,
    replies: Receiver<ServerEnvelope>,
    frames: Arc<RenderSlot>,
    waiting: Arc<AtomicBool>,
    quit: Arc<AtomicBool>,
    interrupt: InterruptFn,
}

impl LocalClient {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        session: SessionId,
        client: Option<ClientId>,
        requests: Sender<ClientEnvelope>,
        replies: Receiver<ServerEnvelope>,
        frames: Arc<RenderSlot>,
        waiting: Arc<AtomicBool>,
        quit: Arc<AtomicBool>,
        interrupt: InterruptFn,
    ) -> Arc<Self> {
        Arc::new(Self {
            session,
            client,
            requests,
            replies,
            frames,
            waiting,
            quit,
            interrupt,
        })
    }
}

impl Client for LocalClient {
    fn send(&self, message: ClientMessage) {
        let _ = self.requests.send(ClientEnvelope {
            session: self.session,
            client: self.client,
            body: message,
        });
    }

    fn recv_timeout(&self, timeout: Duration) -> Option<ServerMessage> {
        if let Ok(envelope) = self.replies.try_recv() {
            return Some(envelope.body);
        }
        self.frames.wait_timeout(timeout);
        if let Some(frame) = self.frames.take() {
            return Some(ServerMessage::Frame(frame));
        }
        self.replies.try_recv().ok().map(|envelope| envelope.body)
    }

    fn interrupt(&self) {
        if !self.waiting.load(Ordering::SeqCst) {
            (self.interrupt)();
        }
    }

    fn quit(&self) {
        self.quit.store(true, Ordering::SeqCst);
        (self.interrupt)();
        self.send(ClientMessage::Quit);
    }

    fn is_stopped(&self) -> bool {
        self.frames.is_quit()
    }
}
