//! zako entry point: terminal UI by default, headless batch modes for tests.

use std::fmt;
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
    let invocation = parse_args(args).map_err(|error| error.to_string())?;
    let options = match invocation {
        Invocation::Help => {
            print_help();
            return Ok(());
        }
        Invocation::Version => {
            println!("zako {VERSION}");
            return Ok(());
        }
        Invocation::Run(options) => options,
    };

    let core_dir = options.core_dir.or_else(zako_platform::core_dir);
    zako_platform::init_steel_home().map_err(|error| format!("STEEL_HOME: {error}"))?;

    match options.input {
        Input::Batch { script } => {
            let outcome = run_headless(HeadlessOptions {
                core_dir,
                script: Some(script),
                steps: Vec::new(),
                steps_source: String::new(),
                open_file: None,
                snapshot_dir: None,
                bless: false,
                init_file: options.init.clone(),
                load_init: options.init.is_some(),
            })?;
            if options.dump_buffer {
                println!("{}", outcome.buffer_text);
            }
            print_frame(&outcome.frame, &options.dump_frame);
            Ok(())
        }
        Input::Keys { script, file } => {
            let text = std::fs::read_to_string(&script)
                .map_err(|error| format!("{}: {error}", script.display()))?;
            let steps = zako_lisp::session::parse(&text)
                .map_err(|error| format!("{}: {error}", script.display()))?;
            let snapshot_dir = options.snapshots.clone().unwrap_or_else(|| {
                script
                    .parent()
                    .map(|parent| parent.join("snapshots"))
                    .unwrap_or_else(|| PathBuf::from("snapshots"))
            });
            let outcome = run_headless(HeadlessOptions {
                core_dir,
                script: None,
                steps,
                steps_source: script.display().to_string(),
                open_file: file,
                snapshot_dir: Some(snapshot_dir),
                bless: options.bless,
                init_file: options.init.clone(),
                load_init: options.init.is_some(),
            })?;
            print_frame(&outcome.frame, &options.dump_frame);
            if options.dump_buffer {
                println!("{}", outcome.buffer_text);
            }
            if options.dump_frame == FrameDump::None && !options.dump_buffer {
                println!(
                    "ok ({} bytes in {})",
                    outcome.buffer_text.len(),
                    outcome.buffer_name
                );
            }
            Ok(())
        }
        Input::Tui {
            file,
            panic_after_start,
        } => {
            if !zako_tui::terminal::stdout_is_tty() {
                return Err("not a terminal; use --batch or --keys".to_string());
            }
            run_interactive(file, core_dir, panic_after_start)
        }
    }
}

fn run_interactive(
    file: Option<PathBuf>,
    core_dir: Option<PathBuf>,
    panic_after_start: bool,
) -> Result<(), String> {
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
        zako_lisp::OwnerChannels {
            input: input_rx,
            input_tx: input_tx.clone(),
            render: render.clone(),
            editor,
            waiting: waiting.clone(),
            quit: quit.clone(),
            ready: ready_tx,
        },
        OwnerOptions {
            core_dir,
            init_file: Some(zako_platform::init_file()),
            load_init: true,
        },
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

    let startup = if panic_after_start {
        zako_tui::Startup::PanicAfterFirstFrame
    } else {
        zako_tui::Startup::Normal
    };
    let ui_result = zako_tui::run_ui(
        zako_tui::UiChannels {
            render: render.clone(),
            input: input_tx,
        },
        waiting,
        quit.clone(),
        interrupt.clone(),
        startup,
    );
    if ui_result.is_err() {
        quit.store(true, std::sync::atomic::Ordering::SeqCst);
        interrupt();
    }

    let owner_result = handle
        .join()
        .map_err(|_| "owner thread panicked".to_string())?;
    ui_result.map_err(|error| format!("terminal: {error}"))?;
    owner_result
}

#[derive(Debug, PartialEq, Eq)]
enum Invocation {
    Help,
    Version,
    Run(Options),
}

#[derive(Debug, PartialEq, Eq)]
enum FrameDump {
    None,
    Text,
    Ansi,
}

#[derive(Debug, PartialEq, Eq)]
struct Options {
    input: Input,
    dump_frame: FrameDump,
    dump_buffer: bool,
    bless: bool,
    snapshots: Option<PathBuf>,
    init: Option<PathBuf>,
    core_dir: Option<PathBuf>,
}

#[derive(Debug, PartialEq, Eq)]
enum Input {
    Tui {
        file: Option<PathBuf>,
        panic_after_start: bool,
    },
    Batch {
        script: PathBuf,
    },
    Keys {
        script: PathBuf,
        file: Option<PathBuf>,
    },
}

#[derive(Debug, PartialEq, Eq)]
enum CliError {
    MissingValue(&'static str),
    UnknownOption(String),
    ConflictingModes,
    BatchTakesNoFile,
    PanicNeedsTui,
    SessionOnlyOption(&'static str),
    InitNeedsHeadless,
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingValue(option) => write!(f, "{option} needs a value"),
            Self::UnknownOption(option) => write!(f, "unknown option: {option}"),
            Self::ConflictingModes => write!(f, "--batch and --keys are mutually exclusive"),
            Self::BatchTakesNoFile => {
                write!(f, "--batch runs a script; pass the file to --keys instead")
            }
            Self::PanicNeedsTui => write!(f, "--panic only applies to the TUI"),
            Self::SessionOnlyOption(option) => {
                write!(f, "{option} only applies to --keys session scripts")
            }
            Self::InitNeedsHeadless => write!(f, "--init only applies to headless modes"),
        }
    }
}

fn parse_args(args: &[String]) -> Result<Invocation, CliError> {
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        return Ok(Invocation::Help);
    }
    if args.iter().any(|arg| arg == "--version") {
        return Ok(Invocation::Version);
    }

    let mut batch = None;
    let mut keys = None;
    let mut file = None;
    let mut core_dir = None;
    let mut dump_frame = FrameDump::None;
    let mut dump_buffer = false;
    let mut bless = false;
    let mut snapshots = None;
    let mut init = None;
    let mut panic_after_start = false;

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--help" | "-h" => return Ok(Invocation::Help),
            "--version" => return Ok(Invocation::Version),
            "--batch" => batch = Some(path_value(args, &mut index, "--batch")?),
            "--keys" => keys = Some(path_value(args, &mut index, "--keys")?),
            "--core" => core_dir = Some(path_value(args, &mut index, "--core")?),
            "--snapshots" => snapshots = Some(path_value(args, &mut index, "--snapshots")?),
            "--init" => init = Some(path_value(args, &mut index, "--init")?),
            "--dump-frame" => dump_frame = FrameDump::Text,
            "--dump-frame=text" => dump_frame = FrameDump::Text,
            "--dump-frame=ansi" => dump_frame = FrameDump::Ansi,
            "--dump-buffer" => dump_buffer = true,
            "--bless" => bless = true,
            "--panic" => panic_after_start = true,
            other if other.starts_with('-') => {
                return Err(CliError::UnknownOption(other.to_string()));
            }
            other => file = Some(PathBuf::from(other)),
        }
        index += 1;
    }

    let input = match (batch, keys) {
        (Some(_), Some(_)) => return Err(CliError::ConflictingModes),
        (Some(script), None) => {
            if file.is_some() {
                return Err(CliError::BatchTakesNoFile);
            }
            if panic_after_start {
                return Err(CliError::PanicNeedsTui);
            }
            if bless {
                return Err(CliError::SessionOnlyOption("--bless"));
            }
            if snapshots.is_some() {
                return Err(CliError::SessionOnlyOption("--snapshots"));
            }
            Input::Batch { script }
        }
        (None, Some(script)) => {
            if panic_after_start {
                return Err(CliError::PanicNeedsTui);
            }
            Input::Keys { script, file }
        }
        (None, None) => {
            if bless {
                return Err(CliError::SessionOnlyOption("--bless"));
            }
            if snapshots.is_some() {
                return Err(CliError::SessionOnlyOption("--snapshots"));
            }
            if init.is_some() {
                return Err(CliError::InitNeedsHeadless);
            }
            Input::Tui {
                file,
                panic_after_start,
            }
        }
    };

    Ok(Invocation::Run(Options {
        input,
        dump_frame,
        dump_buffer,
        bless,
        snapshots,
        init,
        core_dir,
    }))
}

fn path_value(
    args: &[String],
    index: &mut usize,
    option: &'static str,
) -> Result<PathBuf, CliError> {
    *index += 1;
    let value = args.get(*index).ok_or(CliError::MissingValue(option))?;
    Ok(PathBuf::from(value))
}

fn print_frame(frame: &Option<Arc<zako_render::FrameDisplay>>, format: &FrameDump) {
    let Some(display) = frame else {
        if *format != FrameDump::None {
            println!("<no frame>");
        }
        return;
    };
    match format {
        FrameDump::None => {}
        FrameDump::Text => print!("{}", zako_tui::render_text(display)),
        FrameDump::Ansi => print!("{}", zako_tui::render_ansi(display)),
    }
}

fn print_help() {
    println!("zako {VERSION} — a tiny Scheme-powered editor");
    println!();
    println!("usage: zako [FILE]                 open the TUI");
    println!("       zako --batch FILE           load the core and a Scheme test file");
    println!("       zako --keys FILE [opts]     replay a session script headlessly");
    println!();
    println!("options:");
    println!("  --dump-frame[=text|ansi]  print the final frame (plain or colored)");
    println!("  --dump-buffer   print the final buffer contents");
    println!("  --bless         session: write missing snapshots instead of comparing");
    println!("  --snapshots DIR session: where snapshot baselines live");
    println!("  --init FILE     headless: load a user init file before the session");
    println!("  --core DIR      load the Scheme core from DIR instead of searching");
    println!("  --panic         TUI only: panic after the first frame (terminal restore test)");
    println!();
    println!("session: text:/paste:/eval:/sleep:/resize:/mouse:, with expect-* checks");
    println!("         and snapshot: baselines (docs/testing.md)");
    println!();
    println!("keys: C-x C-f open, C-x C-s save, C-x C-c quit, M-x commands, C-g quit");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Invocation, CliError> {
        parse_args(&args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn help_and_version_win_before_mode_validation() {
        assert_eq!(parse(&["--batch", "--help"]).unwrap(), Invocation::Help);
        assert_eq!(parse(&["--version"]).unwrap(), Invocation::Version);
    }

    #[test]
    fn tui_file_is_an_option() {
        assert_eq!(
            parse(&["notes.scm"]).unwrap(),
            Invocation::Run(Options {
                input: Input::Tui {
                    file: Some(PathBuf::from("notes.scm")),
                    panic_after_start: false,
                },
                dump_frame: FrameDump::None,
                dump_buffer: false,
                bless: false,
                snapshots: None,
                init: None,
                core_dir: None,
            })
        );
    }

    #[test]
    fn panic_flag_stays_with_the_tui() {
        let Invocation::Run(options) = parse(&["--panic", "notes.scm"]).unwrap() else {
            panic!("expected run");
        };
        assert_eq!(
            options.input,
            Input::Tui {
                file: Some(PathBuf::from("notes.scm")),
                panic_after_start: true,
            }
        );
        assert_eq!(
            parse(&["--panic", "--batch", "t.scm"]),
            Err(CliError::PanicNeedsTui)
        );
        assert_eq!(
            parse(&["--keys", "k.zkeys", "--panic"]),
            Err(CliError::PanicNeedsTui)
        );
    }

    #[test]
    fn batch_mode_rejects_a_stray_file() {
        assert_eq!(
            parse(&["--batch", "test.scm", "notes.scm"]),
            Err(CliError::BatchTakesNoFile)
        );
    }

    #[test]
    fn batch_and_keys_are_mutually_exclusive() {
        assert_eq!(
            parse(&["--batch", "a.scm", "--keys", "b.zkeys"]),
            Err(CliError::ConflictingModes)
        );
    }

    #[test]
    fn missing_option_values_are_reported() {
        assert_eq!(parse(&["--batch"]), Err(CliError::MissingValue("--batch")));
        assert_eq!(parse(&["--core"]), Err(CliError::MissingValue("--core")));
        assert_eq!(
            parse(&["--snapshots"]),
            Err(CliError::MissingValue("--snapshots"))
        );
        assert_eq!(parse(&["--init"]), Err(CliError::MissingValue("--init")));
    }

    #[test]
    fn core_override_is_carried_without_touching_the_environment() {
        let invocation = parse(&["--core", "lisp/core", "--keys", "keys.zkeys"]).unwrap();
        let Invocation::Run(options) = invocation else {
            panic!("expected run");
        };
        assert_eq!(options.core_dir, Some(PathBuf::from("lisp/core")));
    }

    #[test]
    fn dump_flags_are_independent() {
        let invocation = parse(&["--batch", "t.scm", "--dump-frame", "--dump-buffer"]).unwrap();
        let Invocation::Run(options) = invocation else {
            panic!("expected run");
        };
        assert_eq!(options.dump_frame, FrameDump::Text);
        assert!(options.dump_buffer);
    }

    #[test]
    fn ansi_frame_dump_is_parsed() {
        let invocation = parse(&["--keys", "k.zkeys", "--dump-frame=ansi"]).unwrap();
        let Invocation::Run(options) = invocation else {
            panic!("expected run");
        };
        assert_eq!(options.dump_frame, FrameDump::Ansi);
    }

    #[test]
    fn session_only_options_are_rejected_elsewhere() {
        assert_eq!(
            parse(&["--batch", "t.scm", "--bless"]),
            Err(CliError::SessionOnlyOption("--bless"))
        );
        assert_eq!(
            parse(&["--bless"]),
            Err(CliError::SessionOnlyOption("--bless"))
        );
        assert_eq!(
            parse(&["--snapshots", "dir"]),
            Err(CliError::SessionOnlyOption("--snapshots"))
        );
    }

    #[test]
    fn init_is_headless_only() {
        assert_eq!(
            parse(&["--init", "init.scm"]),
            Err(CliError::InitNeedsHeadless)
        );
        let invocation = parse(&["--keys", "k.zkeys", "--init", "init.scm"]).unwrap();
        let Invocation::Run(options) = invocation else {
            panic!("expected run");
        };
        assert_eq!(options.init, Some(PathBuf::from("init.scm")));
    }

    #[test]
    fn keys_accepts_bless_and_snapshot_dir() {
        let invocation =
            parse(&["--keys", "k.zkeys", "--bless", "--snapshots", "baselines"]).unwrap();
        let Invocation::Run(options) = invocation else {
            panic!("expected run");
        };
        assert!(options.bless);
        assert_eq!(options.snapshots, Some(PathBuf::from("baselines")));
    }

    #[test]
    fn unknown_options_are_rejected() {
        assert_eq!(
            parse(&["--frobnicate"]),
            Err(CliError::UnknownOption("--frobnicate".to_string()))
        );
    }
}
