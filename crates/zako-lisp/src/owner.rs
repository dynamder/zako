//! Owner thread: creates the Steel engine, loads the Scheme core and runs the
//! command loop. Also hosts the headless batch runner.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use parking_lot::Mutex;
use zako_core::Editor;
use zako_protocol::{ClientEnvelope, ReplyRoutes, ServerEnvelope};
use zako_render::{FrameDisplay, RenderSlot};

use crate::engine;
use crate::extension::Extensions;
use crate::runtime::Runtime;

pub use zako_protocol::InterruptFn;

/// Stack for the threads that run Steel.
///
/// The reader, compiler and VM recurse per nested form, and the tree-sitter
/// walks in `zako-lang` are recursive too. `engine::MAX_EVAL_DEPTH` bounds eval
/// source, so this size covers the deepest accepted form plus the surrounding
/// engine frames.
const ENGINE_STACK_SIZE: usize = 64 * 1024 * 1024;

#[derive(Clone, Default)]
pub struct OwnerOptions {
    pub core_dir: Option<PathBuf>,
    pub init_file: Option<PathBuf>,
    pub load_init: bool,
    /// Run the Scheme `zako-startup` entry point after user init.
    pub run_startup: bool,
    /// Session working directory; defaults to the process cwd.
    pub cwd: Option<PathBuf>,
    /// Host services installed before the Scheme core loads.
    pub extensions: Extensions,
    pub tui_only_quit: bool,
}

pub struct HeadlessOptions {
    pub core_dir: Option<PathBuf>,
    pub init: Option<PathBuf>,
    pub script: PathBuf,
    pub open_file: Option<PathBuf>,
    pub size: (u16, u16),
    pub extensions: Extensions,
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

struct OwnerChannels {
    pub mailbox: Receiver<ClientEnvelope>,
    pub replies: Sender<ServerEnvelope>,
    pub reply_routes: ReplyRoutes,
    pub render: Arc<RenderSlot>,
    pub editor: Arc<Mutex<Editor>>,
    pub waiting: Arc<AtomicBool>,
    pub quit: Arc<AtomicBool>,
    pub ready: Sender<Result<InterruptFn, String>>,
}

/// A running owner thread plus the channels a transport needs to talk to it.
pub struct OwnerSession {
    pub requests: Sender<ClientEnvelope>,
    pub replies: Receiver<ServerEnvelope>,
    pub reply_routes: ReplyRoutes,
    pub render: Arc<RenderSlot>,
    pub waiting: Arc<AtomicBool>,
    pub quit: Arc<AtomicBool>,
    pub interrupt: InterruptFn,
    pub handle: std::thread::JoinHandle<Result<(), String>>,
}

/// Start the owner thread and wait until the Scheme core is loaded.
pub fn start(editor: Arc<Mutex<Editor>>, options: OwnerOptions) -> Result<OwnerSession, String> {
    let render = RenderSlot::new();
    let reply_routes = zako_protocol::ReplyRoutes::new();
    let (requests, mailbox) = unbounded();
    let (replies, reply_rx) = unbounded();
    let waiting = Arc::new(AtomicBool::new(false));
    let quit = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx): (_, Receiver<Result<InterruptFn, String>>) = bounded(1);

    let handle = spawn(
        OwnerChannels {
            mailbox,
            replies,
            reply_routes: reply_routes.clone(),
            render: render.clone(),
            editor,
            waiting: waiting.clone(),
            quit: quit.clone(),
            ready: ready_tx,
        },
        options,
    );

    let interrupt = match ready_rx.recv_timeout(Duration::from_secs(30)) {
        Ok(Ok(interrupt)) => interrupt,
        Ok(Err(message)) => {
            let _ = handle.join();
            return Err(message);
        }
        Err(_) => {
            quit.store(true, std::sync::atomic::Ordering::SeqCst);
            let _ = handle.join();
            return Err("timed out starting the Scheme engine".to_string());
        }
    };

    Ok(OwnerSession {
        requests,
        replies: reply_rx,
        reply_routes,
        render,
        waiting,
        quit,
        interrupt,
        handle,
    })
}

fn spawn(
    channels: OwnerChannels,
    options: OwnerOptions,
) -> std::thread::JoinHandle<Result<(), String>> {
    std::thread::Builder::new()
        .name("zako-owner".to_string())
        .stack_size(ENGINE_STACK_SIZE)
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
        options.extensions.clone(),
    );
    runtime.set_tui_only_quit(options.tui_only_quit);
    let _quit_guard = QuitOnDrop(render.clone());
    let mut engine = engine::bootstrap(&runtime, options.core_dir.as_deref())?;
    let controller = engine.get_thread_state_controller();
    let interrupt: InterruptFn = {
        let controller = controller.clone();
        let runtime = runtime.clone();
        Arc::new(move || {
            runtime.request_interrupt();
            controller.interrupt();
        })
    };

    if options.load_init
        && let Some(path) = options.init_file.clone().filter(|path| path.exists())
        && let Err(error) = engine::load_file(&mut engine, &path)
    {
        runtime.set_echo(Some(format!("init error: {error}")), true);
        eprintln!("zako: init error in {}:\n{error}", path.display());
    }

    if let Err(error) = engine::run_hook(&mut engine, "after-init-hook") {
        runtime.set_echo(Some(format!("init hook error: {error}")), true);
        eprintln!("zako: init hook error: {error}");
    }

    if options.run_startup
        && let Err(error) = engine.call_function_by_name_with_args("zako-startup", vec![])
    {
        runtime.set_echo(Some(format!("startup error: {error}")), true);
        eprintln!("zako: startup error: {error}");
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
                    runtime.fail_interrupted_eval(&message);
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

/// Run a Scheme script in a headless session.
///
/// The script is loaded on a dedicated thread so `--batch` gets the same
/// engine stack as the interactive owner instead of the process main stack.
pub fn run_headless(options: HeadlessOptions) -> Result<HeadlessOutcome, String> {
    let handle = std::thread::Builder::new()
        .name("zako-headless".to_string())
        .stack_size(ENGINE_STACK_SIZE)
        .spawn(move || run_headless_inner(options))
        .map_err(|error| format!("spawn headless thread: {error}"))?;
    handle
        .join()
        .map_err(|_| "headless thread panicked".to_string())?
}

fn run_headless_inner(options: HeadlessOptions) -> Result<HeadlessOutcome, String> {
    let HeadlessOptions {
        core_dir,
        init,
        script,
        open_file,
        size,
        extensions,
    } = options;
    zako_platform::prepare_steel_home().map_err(|error| format!("STEEL_HOME: {error}"))?;

    let editor = Arc::new(Mutex::new(Editor::new(size)));
    if let Some(path) = open_file.as_ref() {
        editor
            .lock()
            .open_file(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
    } else {
        editor.lock().resize(size.0, size.1);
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
        zako_protocol::ReplyRoutes::new(),
        render.clone(),
        waiting,
        quit.clone(),
        std::env::current_dir().unwrap_or_default(),
        extensions,
    );
    let mut engine = engine::bootstrap(&runtime, core_dir.as_deref())?;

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

    if let Err(error) = engine::run_hook(&mut engine, "after-init-hook") {
        runtime.set_echo(Some(format!("init hook error: {error}")), true);
        eprintln!("zako: init hook error: {error}");
    }

    engine::load_file(&mut engine, &script)?;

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
