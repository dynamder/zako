//! Single-session local daemon: one Editor/Engine, many clients.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use crossbeam_channel::{Receiver, unbounded};
use parking_lot::Mutex;
use zako_core::ClientId;
use zako_core::Editor;
use zako_lisp::{OwnerOptions, OwnerSession};
use zako_protocol::transport::{Connection, Listener, read_frame, write_frame};
use zako_protocol::{
    ClientEnvelope, ClientMessage, ReplyRoutes, ServerEnvelope, ServerMessage, SessionId,
};
use zako_render::RenderSlot;

pub fn run(core_dir: Option<PathBuf>) -> Result<(), String> {
    zako_platform::prepare_steel_home().map_err(|error| format!("STEEL_HOME: {error}"))?;
    let endpoint =
        zako_platform::prepare_endpoint().map_err(|error| format!("endpoint: {error}"))?;

    let editor = Arc::new(Mutex::new(Editor::new((80, 24))));
    let owner = zako_lisp::start(
        editor,
        OwnerOptions {
            core_dir,
            init_file: Some(zako_platform::init_file()),
            load_init: true,
            cwd: None,
            extensions: crate::extensions(),
        },
    )?;
    let OwnerSession {
        requests,
        replies,
        reply_routes: routes,
        render,
        waiting,
        quit: _,
        interrupt,
        handle,
    } = owner;
    // The daemon has no in-process client: replies go through per-client
    // routes, so dropping the fallback receiver prevents dead-client replies
    // from accumulating.
    drop(replies);
    let _keep_owner_alive = handle;

    let listener =
        Listener::bind(&endpoint).map_err(|error| format!("listen {endpoint}: {error}"))?;
    let bound = listener.local_endpoint().unwrap_or(endpoint);
    eprintln!("zako daemon listening on {bound}");

    spawn_frame_publisher(render, routes.clone());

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
        let id = ClientId(next_client.fetch_add(1, Ordering::SeqCst));
        let (outbound, inbound) = unbounded();
        routes.register(id, outbound);
        install_client(
            id,
            connection,
            inbound,
            requests.clone(),
            routes.clone(),
            waiting.clone(),
            interrupt.clone(),
        );
    }
}

fn install_client(
    id: ClientId,
    connection: Connection,
    inbound: Receiver<ServerEnvelope>,
    requests: crossbeam_channel::Sender<ClientEnvelope>,
    routes: ReplyRoutes,
    waiting: Arc<AtomicBool>,
    interrupt: zako_lisp::InterruptFn,
) {
    let writer = match connection.try_clone() {
        Ok(connection) => connection,
        Err(error) => {
            eprintln!("zako daemon clone: {error}");
            routes.remove(id);
            return;
        }
    };
    std::thread::Builder::new()
        .name(format!("zako-writer-{}", id.0))
        .spawn(move || {
            let mut writer = writer;
            while let Ok(message) = inbound.recv() {
                if write_frame(&mut writer, &message).is_err() {
                    break;
                }
            }
        })
        .expect("spawn daemon writer");

    std::thread::Builder::new()
        .name(format!("zako-reader-{}", id.0))
        .spawn(move || {
            let mut reader = connection;
            while let Ok(envelope) = read_frame::<_, ClientEnvelope>(&mut reader) {
                if matches!(&envelope.body, ClientMessage::Interrupt) {
                    // Mirror the in-process client: only interrupt while the
                    // owner is busy. An idle owner handles C-g as a key.
                    if !waiting.load(Ordering::SeqCst) {
                        interrupt();
                    }
                    continue;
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
            let _ = requests.send(ClientEnvelope {
                session: SessionId(0),
                client: Some(id),
                body: ClientMessage::Detach,
            });
            routes.remove(id);
        })
        .expect("spawn daemon reader");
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
