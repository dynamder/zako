//! In-process transport. A daemon client will implement the same trait over a
//! socket; the frontends do not know which one they have.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;
use zako_render::RenderSlot;

use crate::{
    Client, ClientEnvelope, ClientId, ClientMessage, ClientRole, InterruptFn, ServerEnvelope,
    ServerMessage, SessionId,
};

pub struct LocalClient {
    session: SessionId,
    client: Option<ClientId>,
    role: Mutex<Option<ClientRole>>,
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
        role: ClientRole,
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
            role: Mutex::new(Some(role)),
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
        match &message {
            ClientMessage::Attach { role, .. } => *self.role.lock() = Some(*role),
            ClientMessage::Detach => *self.role.lock() = None,
            _ => {}
        }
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
        if *self.role.lock() == Some(ClientRole::Tui) {
            self.quit.store(true, Ordering::SeqCst);
            (self.interrupt)();
        }
        self.send(ClientMessage::Quit);
    }

    fn is_stopped(&self) -> bool {
        self.frames.is_quit()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn client(role: ClientRole) -> (Arc<LocalClient>, Receiver<ClientEnvelope>, Arc<AtomicUsize>) {
        let (requests, request_rx) = crossbeam_channel::unbounded();
        let (_replies, reply_rx) = crossbeam_channel::unbounded();
        let interrupts = Arc::new(AtomicUsize::new(0));
        let counter = interrupts.clone();
        let client = LocalClient::new(
            SessionId(0),
            Some(ClientId(1)),
            role,
            requests,
            reply_rx,
            RenderSlot::new(),
            Arc::new(AtomicBool::new(false)),
            Arc::new(AtomicBool::new(false)),
            Arc::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
            }),
        );
        (client, request_rx, interrupts)
    }

    #[test]
    fn quit_only_interrupts_an_attached_tui() {
        let (cli, requests, interrupts) = client(ClientRole::Cli);
        cli.quit();
        assert!(matches!(
            requests.try_recv().expect("quit message").body,
            ClientMessage::Quit
        ));
        assert_eq!(interrupts.load(Ordering::SeqCst), 0);
        assert!(!cli.quit.load(Ordering::SeqCst));

        let (tui, requests, interrupts) = client(ClientRole::Tui);
        tui.quit();
        assert!(matches!(
            requests.try_recv().expect("quit message").body,
            ClientMessage::Quit
        ));
        assert_eq!(interrupts.load(Ordering::SeqCst), 1);
        assert!(tui.quit.load(Ordering::SeqCst));
    }

    #[test]
    fn quit_after_detach_does_not_interrupt() {
        let (tui, requests, interrupts) = client(ClientRole::Tui);
        tui.send(ClientMessage::Detach);
        tui.quit();
        assert!(matches!(
            requests.try_recv().expect("detach message").body,
            ClientMessage::Detach
        ));
        assert!(matches!(
            requests.try_recv().expect("quit message").body,
            ClientMessage::Quit
        ));
        assert_eq!(interrupts.load(Ordering::SeqCst), 0);
        assert!(!tui.quit.load(Ordering::SeqCst));
    }
}
