//! Owner thread: creates the Steel engine, loads the Scheme core and runs the
//! command loop. Also hosts the headless batch runner.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use crossbeam_channel::{Receiver, Sender};
use parking_lot::Mutex;
use zako_core::{Editor, InputEvent};
use zako_render::{FrameDisplay, RenderSlot};

use crate::engine;
use crate::runtime::Runtime;

pub type InterruptFn = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Debug, Default)]
pub struct OwnerOptions {
    pub core_dir: Option<PathBuf>,
    pub init_file: Option<PathBuf>,
    pub load_init: bool,
}

pub struct HeadlessOptions {
    pub core_dir: Option<PathBuf>,
    pub init_file: Option<PathBuf>,
    pub load_init: bool,
    pub script: Option<PathBuf>,
    pub steps: Vec<crate::session::Step>,
    /// Name used in check failures, e.g. `lisp/tests/sessions/typing.zkeys`.
    pub steps_source: String,
    pub open_file: Option<PathBuf>,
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
    pub input: Receiver<InputEvent>,
    pub input_tx: Sender<InputEvent>,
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
        input,
        input_tx,
        render,
        editor,
        waiting,
        quit,
        ready,
    } = channels;
    let runtime = Runtime::new(editor, input, input_tx, render.clone(), waiting, quit);
    let _quit_guard = QuitOnDrop(render.clone());
    let mut engine = engine::create_engine(&runtime);
    let controller = engine.get_thread_state_controller();
    let interrupt: InterruptFn = {
        let controller = controller.clone();
        Arc::new(move || controller.interrupt())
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
    zako_platform::prepare_steel_home().map_err(|error| format!("STEEL_HOME: {error}"))?;

    let (script, events, opens) =
        crate::session::Session::split(options.steps_source, options.steps);
    if opens.len() > 1 {
        return Err("一个脚本只能 open 一个文件".to_string());
    }

    let editor = Arc::new(Mutex::new(Editor::new((80, 24))));
    let open = options.open_file.or_else(|| opens.into_iter().next());
    if let Some(path) = open.as_ref() {
        editor
            .lock()
            .open_file(path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
    } else {
        editor.lock().resize(80, 24);
    }
    let render = RenderSlot::new();
    let (tx, rx) = crossbeam_channel::unbounded();
    for event in events {
        tx.send(event).map_err(|error| error.to_string())?;
    }
    if options.script.is_none() {
        tx.send(InputEvent::Quit)
            .map_err(|error| error.to_string())?;
    }
    let waiting = Arc::new(AtomicBool::new(false));
    let quit = Arc::new(AtomicBool::new(false));
    let runtime = Runtime::new(
        editor.clone(),
        rx,
        tx.clone(),
        render.clone(),
        waiting,
        quit.clone(),
    );
    let mut engine = engine::create_engine(&runtime);
    let controller = engine.get_thread_state_controller();
    runtime.attach_session(script);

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
            engine::load_file(&mut engine, &path)?;
        }
    }

    if let Some(script) = options.script.as_ref() {
        engine::load_file(&mut engine, script)?;
    } else {
        loop {
            if runtime.is_quit() {
                break;
            }
            match engine.call_function_by_name_with_args("command-loop", vec![]) {
                Ok(_) => break,
                Err(error) => {
                    let message = error.to_string();
                    if message.contains("Interrupted by user") {
                        controller.resume();
                        continue;
                    }
                    return Err(message);
                }
            }
        }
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
    let (tx, rx) = crossbeam_channel::unbounded();
    let runtime = Runtime::new(
        editor,
        rx,
        tx,
        render,
        Arc::new(AtomicBool::new(false)),
        Arc::new(AtomicBool::new(false)),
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
