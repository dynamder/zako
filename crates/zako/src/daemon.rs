//! Single-session local daemon: one Editor/Engine, many clients.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use crossbeam_channel::{Receiver, bounded, unbounded};
use parking_lot::Mutex;
use zako_core::ClientId;
use zako_core::Editor;
use zako_lisp::{OwnerChannels, OwnerOptions, spawn};
use zako_protocol::transport::{Connection, Listener, read_frame, write_frame};
use zako_protocol::{
    ClientEnvelope, ClientMessage, ClientRole, ReplyRoutes, ServerEnvelope, ServerMessage,
    SessionId,
};
use zako_render::RenderSlot;

pub fn run(core_dir: Option<PathBuf>) -> Result<(), String> {
    zako_platform::prepare_steel_home().map_err(|error| format!("STEEL_HOME: {error}"))?;
    let endpoint =
        zako_platform::prepare_endpoint().map_err(|error| format!("endpoint: {error}"))?;

    let editor = Arc::new(Mutex::new(Editor::new((80, 24))));
    let render = RenderSlot::new();
    let (requests, mailbox) = unbounded();
    let (replies, reply_rx) = unbounded();
    let _keep_replies_alive = reply_rx;
    let routes = zako_protocol::reply_routes();
    let waiting = Arc::new(AtomicBool::new(false));
    let quit = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx): (_, Receiver<Result<zako_protocol::InterruptFn, String>>) =
        bounded(1);

    let handle = spawn(
        OwnerChannels {
            mailbox,
            replies,
            reply_routes: routes.clone(),
            render: render.clone(),
            editor,
            waiting,
            quit: quit.clone(),
            ready: ready_tx,
        },
        OwnerOptions {
            core_dir,
            init_file: Some(zako_platform::init_file()),
            load_init: true,
            cwd: None,
        },
    );

    let interrupt = match ready_rx.recv_timeout(Duration::from_secs(30)) {
        Ok(Ok(interrupt)) => interrupt,
        Ok(Err(message)) => {
            let _ = handle.join();
            return Err(message);
        }
        Err(_) => {
            quit.store(true, Ordering::SeqCst);
            let _ = handle.join();
            return Err("timed out starting the Scheme engine".to_string());
        }
    };

    let listener =
        Listener::bind(&endpoint).map_err(|error| format!("listen {endpoint}: {error}"))?;
    eprintln!("zako daemon listening on {endpoint}");

    let tui: Arc<Mutex<Option<ClientId>>> = Arc::new(Mutex::new(None));
    spawn_frame_publisher(render.clone(), routes.clone(), tui.clone());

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
        routes.lock().expect("reply routes").insert(id, outbound);
        install_client(
            id,
            connection,
            inbound,
            requests.clone(),
            routes.clone(),
            tui.clone(),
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
    tui: Arc<Mutex<Option<ClientId>>>,
    _interrupt: zako_protocol::InterruptFn,
) {
    let writer = match connection.try_clone() {
        Ok(connection) => connection,
        Err(error) => {
            eprintln!("zako daemon clone: {error}");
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
                if let ClientMessage::Attach { role, .. } = &envelope.body
                    && *role == ClientRole::Tui
                {
                    *tui.lock() = Some(id);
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
            routes.lock().expect("reply routes").remove(&id);
        })
        .expect("spawn daemon reader");
}

fn spawn_frame_publisher(
    render: Arc<RenderSlot>,
    routes: ReplyRoutes,
    tui: Arc<Mutex<Option<ClientId>>>,
) {
    std::thread::Builder::new()
        .name("zako-frames".to_string())
        .spawn(move || {
            loop {
                render.wait_timeout(Duration::from_millis(50));
                if render.is_quit() {
                    break;
                }
                let Some(frame) = render.take() else {
                    continue;
                };
                let Some(client) = *tui.lock() else {
                    continue;
                };
                let sender = routes.lock().expect("reply routes").get(&client).cloned();
                if let Some(sender) = sender {
                    let _ = sender.send(ServerEnvelope {
                        session: SessionId(0),
                        body: ServerMessage::Frame(frame),
                    });
                }
            }
        })
        .expect("spawn frame publisher");
}
