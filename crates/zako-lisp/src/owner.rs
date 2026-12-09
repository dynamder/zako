//! Owner thread: creates the Steel engine, loads the Scheme core and runs the
//! command loop. Also hosts the headless batch runner.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;
use zako_core::Editor;
use zako_protocol::{ClientEnvelope, ReplyRoutes, ServerEnvelope};
use zako_render::{FrameDisplay, RenderSlot};

use crate::engine;
use crate::runtime::Runtime;

pub use zako_protocol::InterruptFn;

#[derive(Clone, Debug, Default)]
pub struct OwnerOptions {
    pub core_dir: Option<PathBuf>,
    pub init_file: Option<PathBuf>,
    pub load_init: bool,
    /// Session working directory; defaults to the process cwd.
    pub cwd: Option<PathBuf>,
}

/// Where a headless run takes its input from.
pub enum Source {
    /// Load a Scheme file once, as `--batch` does.
    Script(PathBuf),
    /// Replay `.zkeys` steps through the command loop.
    Steps {
        steps: Vec<crate::session::Step>,
        /// Name used in check failures, e.g. `lisp/tests/sessions/typing.zkeys`.
        source: String,
    },
}

/// How `--keys` runs handle `snapshot:` baselines.
pub enum SnapshotMode {
    Off,
    Compare(PathBuf),
    Bless(PathBuf),
}

pub struct HeadlessOptions {
    pub core_dir: Option<PathBuf>,
    pub init: Option<PathBuf>,
    pub source: Source,
    pub open_file: Option<PathBuf>,
    pub snapshots: SnapshotMode,
}

/// Ensure the UI leaves the alternate screen even if the owner panics.
struct QuitOnDrop(Arc<RenderSlot>);

impl Drop for QuitOnDrop {
    fn drop(&mut self) {
        self.0.quit();
    }
}

pub struct HeadlessOutcome {
    pub frame: Option<Arc<FrameDisplay>>,
    pub buffer_text: String,
    pub buffer_name: String,
}

pub struct OwnerChannels {
    pub mailbox: Receiver<ClientEnvelope>,
    pub replies: Sender<ServerEnvelope>,
    pub reply_routes: ReplyRoutes,
    pub render: Arc<RenderSlot>,
    pub editor: Arc<Mutex<Editor>>,
    pub waiting: Arc<AtomicBool>,
    pub quit: Arc<AtomicBool>,
    pub ready: Sender<Result<InterruptFn, String>>,
}

pub fn spawn(
    channels: OwnerChannels,
    options: OwnerOptions,
) -> std::thread::JoinHandle<Result<(), String>> {
    std::thread::Builder::new()
        .name("zako-owner".to_string())
        .spawn(move || {
            let ready = channels.ready.clone();
            let result = owner_main(channels, options);
            if let Err(message) = &result {
                let _ = ready.send(Err(message.clone()));
            }
            result
        })
        .expect("spawn owner thread")
}

fn owner_main(channels: OwnerChannels, options: OwnerOptions) -> Result<(), String> {
    zako_platform::prepare_steel_home().map_err(|error| format!("STEEL_HOME: {error}"))?;

    let OwnerChannels {
        mailbox,
        replies,
        reply_routes,
        render,
        editor,
        waiting,
        quit,
        ready,
    } = channels;
    let runtime = Runtime::new(
        editor,
        mailbox,
        replies,
        reply_routes,
        render.clone(),
        waiting,
        quit,
        options
            .cwd
            .clone()
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_default()),
    );
    let _quit_guard = QuitOnDrop(render.clone());
    let mut engine = engine::create_engine(&runtime);
    let controller = engine.get_thread_state_controller();
    let interrupt: InterruptFn = {
        let controller = controller.clone();
        let runtime = runtime.clone();
        Arc::new(move || {
            runtime.request_interrupt();
            controller.interrupt();
        })
    };

    engine::load_core(&mut engine, options.core_dir.as_deref())?;
    runtime.set_globals(
        engine
            .globals()
            .iter()
            .map(|name| name.resolve().to_string())
            .collect(),
    );
    if options.load_init {
        if let Some(path) = options.init_file.clone().filter(|path| path.exists()) {
            if let Err(error) = engine::load_file(&mut engine, &path) {
                runtime.set_echo(Some(format!("init error: {error}")), true);
                eprintln!("zako: init error in {}:\n{error}", path.display());
            }
        }
    }

    runtime.redisplay();
    let _ = ready.send(Ok(interrupt));

    let mut failures = 0usize;
    loop {
        if runtime.is_quit() {
            break;
        }
        match engine.call_function_by_name_with_args("command-loop", vec![]) {
            Ok(_) => {
                if runtime.is_quit() {
                    break;
                }
                failures += 1;
            }
            Err(error) => {
                let message = error.to_string();
                if message.contains("Interrupted by user") {
                    runtime.clear_interrupt();
                    controller.resume();
                    failures = 0;
                    continue;
                }
                eprintln!("zako: command loop error: {message}");
                runtime.set_echo(Some(format!("Error: {message}")), true);
                runtime.redisplay();
                failures += 1;
            }
        }
        if failures > 5 {
            runtime.set_echo(Some("Too many errors; exiting".to_string()), true);
            runtime.redisplay();
            break;
        }
    }

    render.quit();
    Ok(())
}

pub fn run_headless(options: HeadlessOptions) -> Result<HeadlessOutcome, String> {
    let HeadlessOptions {
        core_dir,
        init,
        source,
        open_file,
        snapshots,
    } = options;
    zako_platform::prepare_steel_home().map_err(|error| format!("STEEL_HOME: {error}"))?;

    let editor = Arc::new(Mutex::new(Editor::new((80, 24))));
    if let Some(path) = open_file.as_ref() {
        editor
            .lock()
            .open_file(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
    } else {
        editor.lock().resize(80, 24);
    }
    let render = RenderSlot::new();
    let (mailbox_tx, mailbox) = crossbeam_channel::unbounded();
    let _keep_mailbox_alive = mailbox_tx;
    let (replies, reply_rx) = crossbeam_channel::unbounded();
    let _keep_replies_alive = reply_rx;
    let waiting = Arc::new(AtomicBool::new(false));
    let quit = Arc::new(AtomicBool::new(false));
    let runtime = Runtime::new(
        editor.clone(),
        mailbox,
        replies,
        zako_protocol::reply_routes(),
        render.clone(),
        waiting,
        quit.clone(),
        std::env::current_dir().unwrap_or_default(),
    );
    let mut engine = engine::create_engine(&runtime);
    let controller = engine.get_thread_state_controller();

    if let Source::Steps { steps, source } = &source {
        let (snapshot_dir, bless) = match &snapshots {
            SnapshotMode::Off => (PathBuf::from("snapshots"), false),
            SnapshotMode::Compare(dir) => (dir.clone(), false),
            SnapshotMode::Bless(dir) => (dir.clone(), true),
        };
        let session =
            crate::session::Session::new(source.clone(), steps.clone(), snapshot_dir, bless);
        runtime.attach_session(session);
    }

    engine::load_core(&mut engine, core_dir.as_deref())?;
    runtime.set_globals(
        engine
            .globals()
            .iter()
            .map(|name| name.resolve().to_string())
            .collect(),
    );
    if let Some(path) = init.filter(|path| path.exists())
        && let Err(error) = engine::load_file(&mut engine, &path)
    {
        runtime.set_echo(Some(format!("init error: {error}")), true);
        eprintln!(
            "zako: init error in {}:
{error}",
            path.display()
        );
    }

    match source {
        Source::Script(script) => engine::load_file(&mut engine, &script)?,
        Source::Steps { .. } => loop {
            if runtime.is_quit() {
                break;
            }
            match engine.call_function_by_name_with_args("command-loop", vec![]) {
                Ok(_) => break,
                Err(error) => {
                    if let Some(failure) = runtime.session_failure() {
                        return Err(failure);
                    }
                    let message = error.to_string();
                    if message.contains("Interrupted by user") {
                        controller.resume();
                        continue;
                    }
                    return Err(message);
                }
            }
        },
    }

    runtime.finish_session();
    if let Some(failure) = runtime.session_failure() {
        return Err(failure);
    }
    runtime.redisplay();
    let frame = render.take();
    let (buffer_text, buffer_name) = {
        let editor = editor.lock();
        (
            editor.current_buffer().text(),
            editor.current_buffer().name.clone(),
        )
    };
    Ok(HeadlessOutcome {
        frame,
        buffer_text,
        buffer_name,
    })
}

/// Run a single Scheme expression in a fresh engine (used by tests/tools).
pub fn eval_once(source: &str) -> Result<String, String> {
    let editor = Arc::new(Mutex::new(Editor::new((80, 24))));
    let render = RenderSlot::new();
    let (mailbox_tx, mailbox) = crossbeam_channel::unbounded();
    let _keep_mailbox_alive = mailbox_tx;
    let (replies, reply_rx) = crossbeam_channel::unbounded();
    let _keep_replies_alive = reply_rx;
    let runtime = Runtime::new(
        editor,
        mailbox,
        replies,
        zako_protocol::reply_routes(),
        render,
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
        std::env::current_dir().unwrap_or_default(),
    );
    let mut engine = engine::create_engine(&runtime);
    engine::load_core(&mut engine, None)?;
    runtime.set_globals(
        engine
            .globals()
            .iter()
            .map(|name| name.resolve().to_string())
            .collect(),
    );
    let value = engine
        .run(source.to_string())
        .map_err(|error| error.to_string())?;
    Ok(value
        .last()
        .map(|value| format!("{value}"))
        .unwrap_or_default())
}
