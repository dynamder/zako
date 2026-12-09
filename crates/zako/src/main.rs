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
use zako_lisp::{HeadlessOptions, InterruptFn, OwnerOptions, SnapshotMode, Source, run_headless};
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

    zako_platform::init_steel_home().map_err(|error| format!("STEEL_HOME: {error}"))?;

    match options.mode {
        Mode::Tui(tui) => run_interactive(tui, options.core_dir),
        Mode::Batch(batch) => run_batch(options.core_dir, batch),
        Mode::Keys(keys) => run_keys(options.core_dir, keys),
    }
}

fn run_batch(core_dir: Option<PathBuf>, options: BatchOptions) -> Result<(), String> {
    let outcome = run_headless(HeadlessOptions {
        core_dir,
        init: options.init,
        source: Source::Script(options.script),
        open_file: None,
        snapshots: SnapshotMode::Off,
    })?;
    print_outcome(&outcome, &options.output);
    Ok(())
}

fn run_keys(core_dir: Option<PathBuf>, options: KeysOptions) -> Result<(), String> {
    let text = std::fs::read_to_string(&options.script)
        .map_err(|error| format!("{}: {error}", options.script.display()))?;
    let steps = zako_lisp::session::parse(&text)
        .map_err(|error| format!("{}: {error}", options.script.display()))?;
    let snapshot_dir = options.snapshots.unwrap_or_else(|| {
        options
            .script
            .parent()
            .map(|parent| parent.join("snapshots"))
            .unwrap_or_else(|| PathBuf::from("snapshots"))
    });
    let snapshots = if options.bless {
        SnapshotMode::Bless(snapshot_dir)
    } else {
        SnapshotMode::Compare(snapshot_dir)
    };
    let outcome = run_headless(HeadlessOptions {
        core_dir,
        init: options.init,
        source: Source::Steps {
            steps,
            source: options.script.display().to_string(),
        },
        open_file: options.file,
        snapshots,
    })?;
    print_outcome(&outcome, &options.output);
    if options.output.frame == FrameDump::None && !options.output.buffer {
        println!(
            "ok ({} bytes in {})",
            outcome.buffer_text.len(),
            outcome.buffer_name
        );
    }
    Ok(())
}

fn print_outcome(outcome: &zako_lisp::HeadlessOutcome, output: &HeadlessOutput) {
    print_frame(&outcome.frame, &output.frame);
    if output.buffer {
        println!("{}", outcome.buffer_text);
    }
}

fn run_interactive(options: TuiOptions, core_dir: Option<PathBuf>) -> Result<(), String> {
    if !zako_tui::terminal::stdout_is_tty() {
        return Err("not a terminal; use --batch or --keys".to_string());
    }
    let (width, height) = zako_tui::terminal::terminal_size().unwrap_or((80, 24));
    let editor = Arc::new(Mutex::new(Editor::new((width, height))));
    if let Some(path) = options.file {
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
            quit.store(true, std::sync::atomic::Ordering::SeqCst);
            let _ = handle.join();
            return Err("timed out starting the Scheme engine".to_string());
        }
    };

    let startup = if options.panic_after_start {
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
struct Options {
    core_dir: Option<PathBuf>,
    mode: Mode,
}

#[derive(Debug, PartialEq, Eq)]
enum Mode {
    Tui(TuiOptions),
    Batch(BatchOptions),
    Keys(KeysOptions),
}

#[derive(Debug, PartialEq, Eq)]
struct TuiOptions {
    file: Option<PathBuf>,
    panic_after_start: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct BatchOptions {
    script: PathBuf,
    init: Option<PathBuf>,
    output: HeadlessOutput,
}

#[derive(Debug, PartialEq, Eq)]
struct KeysOptions {
    script: PathBuf,
    file: Option<PathBuf>,
    init: Option<PathBuf>,
    snapshots: Option<PathBuf>,
    bless: bool,
    output: HeadlessOutput,
}

struct RawArgs {
    batch: Option<PathBuf>,
    keys: Option<PathBuf>,
    file: Option<PathBuf>,
    core_dir: Option<PathBuf>,
    dump_frame: FrameDump,
    dump_buffer: bool,
    bless: bool,
    snapshots: Option<PathBuf>,
    init: Option<PathBuf>,
    panic_after_start: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct HeadlessOutput {
    frame: FrameDump,
    buffer: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum FrameDump {
    None,
    Text,
    Ansi,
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
    DumpNeedsHeadless,
    MultipleFiles,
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
            Self::DumpNeedsHeadless => {
                write!(f, "--dump-frame/--dump-buffer only apply to headless modes")
            }
            Self::MultipleFiles => write!(f, "only one file can be opened at a time"),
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

    let raw = collect_args(args)?;
    let output = HeadlessOutput {
        frame: raw.dump_frame,
        buffer: raw.dump_buffer,
    };
    let mode = match (raw.batch, raw.keys) {
        (Some(_), Some(_)) => return Err(CliError::ConflictingModes),
        (Some(script), None) => {
            if raw.file.is_some() {
                return Err(CliError::BatchTakesNoFile);
            }
            if raw.panic_after_start {
                return Err(CliError::PanicNeedsTui);
            }
            if raw.bless {
                return Err(CliError::SessionOnlyOption("--bless"));
            }
            if raw.snapshots.is_some() {
                return Err(CliError::SessionOnlyOption("--snapshots"));
            }
            Mode::Batch(BatchOptions {
                script,
                init: raw.init,
                output,
            })
        }
        (None, Some(script)) => {
            if raw.panic_after_start {
                return Err(CliError::PanicNeedsTui);
            }
            Mode::Keys(KeysOptions {
                script,
                file: raw.file,
                init: raw.init,
                snapshots: raw.snapshots,
                bless: raw.bless,
                output,
            })
        }
        (None, None) => {
            if raw.bless {
                return Err(CliError::SessionOnlyOption("--bless"));
            }
            if raw.snapshots.is_some() {
                return Err(CliError::SessionOnlyOption("--snapshots"));
            }
            if raw.init.is_some() {
                return Err(CliError::InitNeedsHeadless);
            }
            if output.frame != FrameDump::None || output.buffer {
                return Err(CliError::DumpNeedsHeadless);
            }
            Mode::Tui(TuiOptions {
                file: raw.file,
                panic_after_start: raw.panic_after_start,
            })
        }
    };

    Ok(Invocation::Run(Options {
        core_dir: raw.core_dir,
        mode,
    }))
}

fn collect_args(args: &[String]) -> Result<RawArgs, CliError> {
    let mut raw = RawArgs {
        batch: None,
        keys: None,
        file: None,
        core_dir: None,
        dump_frame: FrameDump::None,
        dump_buffer: false,
        bless: false,
        snapshots: None,
        init: None,
        panic_after_start: false,
    };

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--batch" => raw.batch = Some(path_value(args, &mut index, "--batch")?),
            "--keys" => raw.keys = Some(path_value(args, &mut index, "--keys")?),
            "--core" => raw.core_dir = Some(path_value(args, &mut index, "--core")?),
            "--snapshots" => raw.snapshots = Some(path_value(args, &mut index, "--snapshots")?),
            "--init" => raw.init = Some(path_value(args, &mut index, "--init")?),
            "--dump-frame" | "--dump-frame=text" => raw.dump_frame = FrameDump::Text,
            "--dump-frame=ansi" => raw.dump_frame = FrameDump::Ansi,
            "--dump-buffer" => raw.dump_buffer = true,
            "--bless" => raw.bless = true,
            "--panic" => raw.panic_after_start = true,
            other if other.starts_with('-') => {
                return Err(CliError::UnknownOption(other.to_string()));
            }
            other => {
                if raw.file.is_some() {
                    return Err(CliError::MultipleFiles);
                }
                raw.file = Some(PathBuf::from(other));
            }
        }
        index += 1;
    }
    Ok(raw)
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
    println!("  --dump-frame[=text|ansi]  headless: print the final frame (plain/colored)");
    println!("  --dump-buffer   headless: print the final buffer contents");
    println!("  --bless         session: write missing snapshots instead of comparing");
    println!("  --snapshots DIR session: where snapshot baselines live");
    println!("  --init FILE     headless: load a user init file before the session");
    println!("  --core DIR      load the Scheme core from DIR instead of searching");
    println!("  --panic         TUI only: panic after the first frame (terminal restore test)");
    println!();
    println!("session: text:/paste:/eval:/sleep:/resize:/mouse:, with expect-* checks");
    println!("         and snapshot: baselines (docs/testing.md)");
    println!();
    println!("keys: C-x C-f open, C-x C-s save, C-x C-c quit, M-x commands, F10/C-q force quit");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Invocation, CliError> {
        parse_args(&args.iter().map(|arg| arg.to_string()).collect::<Vec<_>>())
    }

    fn mode(args: &[&str]) -> Mode {
        let Invocation::Run(options) = parse(args).expect("parse") else {
            panic!("expected run");
        };
        options.mode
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
                core_dir: None,
                mode: Mode::Tui(TuiOptions {
                    file: Some(PathBuf::from("notes.scm")),
                    panic_after_start: false,
                }),
            })
        );
    }

    #[test]
    fn panic_flag_stays_with_the_tui() {
        assert_eq!(
            mode(&["--panic", "notes.scm"]),
            Mode::Tui(TuiOptions {
                file: Some(PathBuf::from("notes.scm")),
                panic_after_start: true,
            })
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
        let Invocation::Run(options) =
            parse(&["--core", "lisp/core", "--keys", "keys.zkeys"]).unwrap()
        else {
            panic!("expected run");
        };
        assert_eq!(options.core_dir, Some(PathBuf::from("lisp/core")));
    }

    #[test]
    fn dump_flags_are_independent() {
        let Mode::Batch(batch) = mode(&["--batch", "t.scm", "--dump-frame", "--dump-buffer"])
        else {
            panic!("expected batch");
        };
        assert_eq!(batch.output.frame, FrameDump::Text);
        assert!(batch.output.buffer);
    }

    #[test]
    fn ansi_frame_dump_is_parsed() {
        let Mode::Keys(keys) = mode(&["--keys", "k.zkeys", "--dump-frame=ansi"]) else {
            panic!("expected keys");
        };
        assert_eq!(keys.output.frame, FrameDump::Ansi);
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
    fn dump_flags_are_headless_only() {
        assert_eq!(parse(&["--dump-frame"]), Err(CliError::DumpNeedsHeadless));
        assert_eq!(parse(&["--dump-buffer"]), Err(CliError::DumpNeedsHeadless));
    }

    #[test]
    fn init_is_headless_only() {
        assert_eq!(
            parse(&["--init", "init.scm"]),
            Err(CliError::InitNeedsHeadless)
        );
        let Mode::Keys(keys) = mode(&["--keys", "k.zkeys", "--init", "init.scm"]) else {
            panic!("expected keys");
        };
        assert_eq!(keys.init, Some(PathBuf::from("init.scm")));
    }

    #[test]
    fn keys_accepts_bless_and_snapshot_dir() {
        let Mode::Keys(keys) = mode(&["--keys", "k.zkeys", "--bless", "--snapshots", "baselines"])
        else {
            panic!("expected keys");
        };
        assert!(keys.bless);
        assert_eq!(keys.snapshots, Some(PathBuf::from("baselines")));
    }

    #[test]
    fn only_one_file_is_accepted() {
        assert_eq!(parse(&["a.scm", "b.scm"]), Err(CliError::MultipleFiles));
    }

    #[test]
    fn unknown_options_are_rejected() {
        assert_eq!(
            parse(&["--frobnicate"]),
            Err(CliError::UnknownOption("--frobnicate".to_string()))
        );
    }
}
