//! zako entry point: terminal UI by default, headless batch modes for tests.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use crossbeam_channel::{Receiver, bounded, unbounded};
use parking_lot::Mutex;
use zako_core::Editor;
use zako_lisp::{HeadlessOptions, InterruptFn, OwnerOptions, run_headless};
use zako_render::RenderSlot;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("zako: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let mut batch: Option<PathBuf> = None;
    let mut keys: Option<PathBuf> = None;
    let mut dump_frame = false;
    let mut dump_buffer = false;
    let mut file: Option<PathBuf> = None;

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--help" | "-h" => {
                print_help();
                return Ok(());
            }
            "--version" => {
                println!("zako {VERSION}");
                return Ok(());
            }
            "--batch" => {
                index += 1;
                batch = Some(PathBuf::from(
                    args.get(index).ok_or("--batch needs a file")?,
                ));
            }
            "--keys" => {
                index += 1;
                keys = Some(PathBuf::from(args.get(index).ok_or("--keys needs a file")?));
            }
            "--dump-frame" => dump_frame = true,
            "--dump-buffer" => dump_buffer = true,
            "--core" => {
                index += 1;
                let dir = args.get(index).ok_or("--core needs a directory")?;
                // SAFETY: single-threaded arg parsing before any engine exists.
                unsafe { std::env::set_var("ZAKO_CORE_DIR", dir) };
            }
            other if other.starts_with('-') => {
                return Err(format!("unknown option: {other}"));
            }
            other => file = Some(PathBuf::from(other)),
        }
        index += 1;
    }

    let core_dir = zako_platform::core_dir();

    if let Some(script) = batch {
        let outcome = run_headless(HeadlessOptions {
            core_dir,
            init_file: None,
            load_init: false,
            script: Some(script),
            keys: Vec::new(),
            open_file: None,
        })?;
        if dump_buffer {
            println!("{}", outcome.buffer_text);
        }
        if dump_frame {
            print_frame(&outcome.frame);
        }
        return Ok(());
    }

    if let Some(key_file) = keys {
        let text = std::fs::read_to_string(&key_file)
            .map_err(|error| format!("{}: {error}", key_file.display()))?;
        let events = zako_lisp::engine::parse_key_script(&text);
        let outcome = run_headless(HeadlessOptions {
            core_dir,
            init_file: None,
            load_init: false,
            script: None,
            keys: events,
            open_file: file.clone(),
        })?;
        if dump_frame {
            print_frame(&outcome.frame);
        }
        if dump_buffer {
            println!("{}", outcome.buffer_text);
        }
        if !dump_frame && !dump_buffer {
            println!(
                "ok ({} bytes in {})",
                outcome.buffer_text.len(),
                outcome.buffer_name
            );
        }
        return Ok(());
    }

    if !zako_tui::terminal::stdout_is_tty() {
        return Err("not a terminal; use --batch or --keys".to_string());
    }

    run_interactive(file)
}

fn run_interactive(file: Option<PathBuf>) -> Result<(), String> {
    let (width, height) = zako_tui::terminal::terminal_size().unwrap_or((80, 24));
    let editor = Arc::new(Mutex::new(Editor::new((width, height))));
    if let Some(path) = file {
        editor
            .lock()
            .open_file(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
    }

    let render = RenderSlot::new();
    let (input_tx, input_rx) = unbounded();
    let waiting = Arc::new(AtomicBool::new(false));
    let quit = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx): (_, Receiver<Result<InterruptFn, String>>) = bounded(1);

    let handle = zako_lisp::spawn(
        input_rx,
        input_tx.clone(),
        render.clone(),
        editor,
        waiting.clone(),
        quit.clone(),
        OwnerOptions {
            core_dir: core_dir(),
            init_file: Some(zako_platform::init_file()),
            load_init: true,
        },
        ready_tx,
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

    let ui_result = zako_tui::run_ui(
        zako_tui::UiChannels {
            render: render.clone(),
            input: input_tx,
        },
        waiting,
        quit.clone(),
        interrupt.clone(),
    );
    if ui_result.is_err() {
        // Make sure a still-running owner does not keep the process alive.
        quit.store(true, std::sync::atomic::Ordering::SeqCst);
        interrupt();
    }

    let owner_result = handle
        .join()
        .map_err(|_| "owner thread panicked".to_string())?;
    ui_result.map_err(|error| format!("terminal: {error}"))?;
    owner_result
}

fn core_dir() -> Option<PathBuf> {
    zako_platform::core_dir()
}

fn print_frame(frame: &Option<Arc<zako_render::FrameDisplay>>) {
    match frame {
        Some(display) => print!("{}", zako_tui::render_text(display)),
        None => println!("<no frame>"),
    }
}

fn print_help() {
    println!("zako {VERSION} — a tiny Scheme-powered editor");
    println!();
    println!("usage: zako [FILE]                 open the TUI");
    println!("       zako --batch FILE           load the core and a Scheme test file");
    println!("       zako --keys FILE [opts]     replay a key script headlessly");
    println!();
    println!("options:");
    println!("  --dump-frame    print the final frame as text");
    println!("  --dump-buffer   print the final buffer contents");
    println!("  --core DIR      load Scheme core from DIR instead of the embedded copy");
    println!();
    println!("keys: C-x C-f open, C-x C-s save, C-x C-c quit, M-x commands, C-g quit");
}
