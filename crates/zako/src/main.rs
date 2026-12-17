//! zako entry point: terminal UI by default, CLI and headless modes for tests.

mod cli;
mod daemon;

use std::fmt;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use parking_lot::Mutex;
use zako_core::Editor;
use zako_lisp::{HeadlessOptions, OwnerOptions, run_headless};
use zako_protocol::{
    Client, ClientId, ClientMessage, ClientRole, LocalClient, Query, QueryResult, RemoteClient,
    SessionId, VERSION,
};

pub(crate) fn extensions() -> zako_lisp::Extensions {
    Arc::from([Arc::new(zako_lsp_host::LspExtension::new()) as Arc<dyn zako_lisp::Extension>])
}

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
        Mode::Cli(cli) => run_cli(cli, options.core_dir),
        Mode::OneShot(one_shot) => run_one_shot(one_shot, options.core_dir),
        Mode::Batch(batch) => run_batch(options.core_dir, batch),
        Mode::Daemon => daemon::run(options.core_dir),
    }
}

fn run_batch(core_dir: Option<PathBuf>, options: BatchOptions) -> Result<(), String> {
    let outcome = run_headless(HeadlessOptions {
        core_dir,
        init: options.init,
        script: options.script,
        open_file: None,
        size: options.size,
        extensions: extensions(),
    })?;
    print_outcome(&outcome, &options.output);
    Ok(())
}

fn print_outcome(outcome: &zako_lisp::HeadlessOutcome, output: &HeadlessOutput) {
    print_frame(&outcome.frame, &output.frame);
    if output.buffer {
        println!("{}", outcome.buffer_text);
    }
}

struct LocalSession {
    client: Arc<dyn Client>,
    quit: Arc<std::sync::atomic::AtomicBool>,
    interrupt: zako_lisp::InterruptFn,
    handle: std::thread::JoinHandle<Result<(), String>>,
}

impl LocalSession {
    fn shutdown(&self) {
        self.quit.store(true, std::sync::atomic::Ordering::SeqCst);
        (self.interrupt)();
        self.client.send(ClientMessage::Quit);
    }
}

fn start_session(
    file: Option<PathBuf>,
    init: Option<PathBuf>,
    core_dir: Option<PathBuf>,
    size: (u16, u16),
    role: ClientRole,
    run_startup: bool,
) -> Result<LocalSession, String> {
    let editor = Arc::new(Mutex::new(Editor::new(size)));
    if let Some(path) = file {
        editor
            .lock()
            .open_file(&path)
            .map_err(|error| format!("{}: {error}", path.display()))?;
    }

    let owner = zako_lisp::start(
        editor,
        OwnerOptions {
            core_dir,
            init_file: Some(init.unwrap_or_else(zako_platform::init_file)),
            load_init: true,
            run_startup,
            cwd: None,
            extensions: extensions(),
            tui_only_quit: false,
        },
    )?;
    let quit = owner.quit.clone();
    let interrupt = owner.interrupt.clone();
    let client = LocalClient::new(
        SessionId(0),
        Some(ClientId(1)),
        role,
        owner.requests,
        owner.replies,
        owner.render,
        owner.waiting,
        owner.quit,
        owner.interrupt,
    );
    client.send(ClientMessage::Attach {
        role,
        cwd: std::env::current_dir().unwrap_or_default(),
        name: format!("{role:?}"),
    });
    Ok(LocalSession {
        client,
        quit,
        interrupt,
        handle: owner.handle,
    })
}

fn connect(role: ClientRole, name: &str) -> Result<Arc<RemoteClient>, String> {
    let endpoint =
        zako_platform::prepare_endpoint().map_err(|error| format!("endpoint: {error}"))?;
    RemoteClient::connect(
        &endpoint,
        role,
        std::env::current_dir().unwrap_or_default(),
        name.to_string(),
        Arc::new(|| {}),
    )
    .map_err(|error| match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused => {
            format!("no running daemon on {endpoint}; start one with zako --daemon")
        }
        _ => format!("connect {endpoint}: {error}"),
    })
}

fn run_interactive(options: TuiOptions, core_dir: Option<PathBuf>) -> Result<(), String> {
    if !zako_tui::terminal::stdout_is_tty() {
        return Err("not a terminal; use --cli or --batch".to_string());
    }
    let (width, height) = zako_tui::terminal::terminal_size().unwrap_or((80, 24));

    let startup = if options.panic_after_start {
        zako_tui::Startup::PanicAfterFirstFrame
    } else {
        zako_tui::Startup::Normal
    };

    if options.connect {
        let client = connect(ClientRole::Tui, "tui")?;
        let ui_result = zako_tui::run_ui(client.clone(), startup);
        client.detach();
        return ui_result.map_err(|error| format!("terminal: {error}"));
    }

    let session = start_session(
        options.file,
        None,
        core_dir,
        (width, height),
        ClientRole::Tui,
        true,
    )?;
    let ui_result = zako_tui::run_ui(session.client.clone(), startup);
    if ui_result.is_err() {
        session.shutdown();
    }

    let owner_result = session
        .handle
        .join()
        .map_err(|_| "owner thread panicked".to_string())?;
    ui_result.map_err(|error| format!("terminal: {error}"))?;
    owner_result
}

fn run_cli(options: CliOptions, core_dir: Option<PathBuf>) -> Result<(), String> {
    if options.connect {
        let client = connect(ClientRole::Cli, "cli")?;
        let result = cli::run(client.clone());
        client.detach();
        return result;
    }

    let session = start_session(
        options.file,
        None,
        core_dir,
        options.size,
        ClientRole::Cli,
        true,
    )?;
    let result = cli::run(session.client.clone());
    session.shutdown();
    let owner_result = session
        .handle
        .join()
        .map_err(|_| "owner thread panicked".to_string())?;
    result?;
    owner_result
}

fn run_one_shot(options: OneShotOptions, core_dir: Option<PathBuf>) -> Result<(), String> {
    // The version is a property of this binary, not of a session.
    if let OneShotAction::Query(path) = &options.action
        && path == "version"
    {
        return print_one_shot(QueryResult::Text(VERSION.to_string()), &options);
    }
    if let OneShotAction::Load(paths) = &options.action {
        for path in paths {
            zako_lisp::engine::ensure_file_depth(path)?;
        }
    }
    if options.connect {
        let client: Arc<dyn Client> = connect(ClientRole::Cli, "one-shot")?;
        let result = one_shot_result(&client, &options)?;
        client.detach();
        return print_one_shot(result, &options);
    }

    let session = start_session(
        options.file.clone(),
        options.init.clone(),
        core_dir,
        options.size,
        ClientRole::Cli,
        false,
    )?;
    let client = session.client.clone();
    let result = one_shot_result(&client, &options)?;
    session.shutdown();
    let owner_result = session
        .handle
        .join()
        .map_err(|_| "owner thread panicked".to_string())?;
    print_one_shot(result, &options)?;
    owner_result
}

fn one_shot_result(
    client: &Arc<dyn Client>,
    options: &OneShotOptions,
) -> Result<QueryResult, String> {
    match &options.action {
        OneShotAction::Query(path) => query_result(client, path),
        OneShotAction::Eval(source) => cli::exchange(
            client,
            1,
            ClientMessage::Eval {
                id: 1,
                source: source.clone(),
            },
        ),
        OneShotAction::Load(paths) => {
            let paths = paths
                .iter()
                .map(|path| {
                    std::path::absolute(path)
                        .map_err(|error| format!("{}: {error}", path.display()))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let loads = paths
                .iter()
                .map(|path| {
                    format!(
                        "(load \"{}\")",
                        zako_lisp::engine::scheme_path(path.as_path())
                    )
                })
                .collect::<Vec<_>>()
                .join(" ");
            cli::exchange(
                client,
                1,
                ClientMessage::Eval {
                    id: 1,
                    source: format!("(begin {loads})"),
                },
            )
        }
    }
}

fn query_result(client: &Arc<dyn Client>, path: &str) -> Result<QueryResult, String> {
    if path == "snapshot-version" {
        return cli::exchange(
            client,
            1,
            ClientMessage::Query {
                id: 1,
                query: Query::SnapshotVersion,
            },
        );
    }
    if path == "frame" || path.starts_with("frame/") {
        return cli::exchange(
            client,
            1,
            ClientMessage::Query {
                id: 1,
                query: Query::Frame,
            },
        );
    }
    if let Some(buffer) = buffer_text_id(path) {
        return cli::exchange(
            client,
            1,
            ClientMessage::Query {
                id: 1,
                query: Query::BufferText {
                    buffer,
                    start: 0,
                    end: usize::MAX,
                },
            },
        );
    }
    Err(format!(
        "unknown query: {path} (use --eval \"(zako-state)\" for the state document)"
    ))
}

fn buffer_text_id(path: &str) -> Option<u64> {
    path.strip_prefix("buffer/")?
        .strip_suffix("/text")?
        .parse()
        .ok()
}

fn print_one_shot(result: QueryResult, options: &OneShotOptions) -> Result<(), String> {
    match result {
        QueryResult::Text(text) => println!("{text}"),
        QueryResult::Frame(frame) => {
            if options.json {
                println!("{}", serde_json::to_string(&frame).unwrap_or_default());
            } else {
                print!("{}", zako_tui::render_text(&frame));
            }
        }
        QueryResult::Error(error) => return Err(error),
    }
    Ok(())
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
    Daemon,
    Tui(TuiOptions),
    Cli(CliOptions),
    OneShot(OneShotOptions),
    Batch(BatchOptions),
}

#[derive(Debug, PartialEq, Eq)]
struct TuiOptions {
    file: Option<PathBuf>,
    panic_after_start: bool,
    connect: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct CliOptions {
    file: Option<PathBuf>,
    size: (u16, u16),
    connect: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct OneShotOptions {
    action: OneShotAction,
    file: Option<PathBuf>,
    size: (u16, u16),
    init: Option<PathBuf>,
    json: bool,
    connect: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum OneShotAction {
    Query(String),
    Eval(String),
    Load(Vec<PathBuf>),
}

#[derive(Debug, PartialEq, Eq)]
struct BatchOptions {
    script: PathBuf,
    init: Option<PathBuf>,
    size: (u16, u16),
    output: HeadlessOutput,
}

struct RawArgs {
    daemon: bool,
    connect: bool,
    batch: Option<PathBuf>,
    cli: bool,
    query: Option<String>,
    eval: Option<String>,
    load: Vec<PathBuf>,
    size: Option<(u16, u16)>,
    json: bool,
    file: Option<PathBuf>,
    core_dir: Option<PathBuf>,
    dump_frame: FrameDump,
    dump_buffer: bool,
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
    CliTakesNoOption(&'static str),
    QueryAndEval,
    BadSize,
    BatchTakesNoFile,
    PanicNeedsTui,
    InitNeedsHeadless,
    DumpNeedsHeadless,
    MultipleFiles,
}

impl fmt::Display for CliError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingValue(option) => write!(f, "{option} needs a value"),
            Self::UnknownOption(option) => write!(f, "unknown option: {option}"),
            Self::ConflictingModes => write!(f, "--batch and --cli are mutually exclusive"),
            Self::CliTakesNoOption(option) => write!(f, "{option} does not apply to --cli"),
            Self::QueryAndEval => write!(f, "--query and --eval are mutually exclusive"),
            Self::BadSize => write!(f, "--size expects WIDTHxHEIGHT"),
            Self::BatchTakesNoFile => write!(f, "--batch runs a script; it takes no file"),
            Self::PanicNeedsTui => write!(f, "--panic only applies to the TUI"),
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
    if raw.daemon {
        if raw.connect
            || raw.cli
            || raw.batch.is_some()
            || raw.query.is_some()
            || raw.eval.is_some()
            || raw.file.is_some()
            || raw.init.is_some()
            || raw.panic_after_start
            || output.frame != FrameDump::None
            || output.buffer
        {
            return Err(CliError::ConflictingModes);
        }
        return Ok(Invocation::Run(Options {
            core_dir: raw.core_dir,
            mode: Mode::Daemon,
        }));
    }
    if raw.query.is_some() || raw.eval.is_some() || !raw.load.is_empty() {
        let actions = raw.query.is_some() as usize
            + raw.eval.is_some() as usize
            + (!raw.load.is_empty()) as usize;
        if actions > 1 {
            return Err(CliError::QueryAndEval);
        }
        if raw.cli || raw.batch.is_some() {
            return Err(CliError::ConflictingModes);
        }
        if raw.panic_after_start {
            return Err(CliError::PanicNeedsTui);
        }
        if raw.connect && raw.init.is_some() {
            return Err(CliError::CliTakesNoOption("--init with --connect"));
        }
        if output.frame != FrameDump::None || output.buffer {
            return Err(CliError::CliTakesNoOption("--dump-frame/--dump-buffer"));
        }
        let action = match (raw.query, raw.eval, raw.load.is_empty()) {
            (Some(query), None, true) => OneShotAction::Query(query),
            (None, Some(eval), true) => OneShotAction::Eval(eval),
            (None, None, false) => OneShotAction::Load(raw.load),
            _ => return Err(CliError::QueryAndEval),
        };
        return Ok(Invocation::Run(Options {
            core_dir: raw.core_dir,
            mode: Mode::OneShot(OneShotOptions {
                action,
                file: raw.file,
                size: raw.size.unwrap_or((80, 24)),
                init: raw.init,
                json: raw.json,
                connect: raw.connect,
            }),
        }));
    }

    if raw.cli {
        if raw.connect && raw.file.is_some() {
            return Err(CliError::CliTakesNoOption("--connect with FILE"));
        }
        if raw.batch.is_some() {
            return Err(CliError::ConflictingModes);
        }
        if raw.panic_after_start {
            return Err(CliError::PanicNeedsTui);
        }
        if raw.init.is_some() {
            return Err(CliError::CliTakesNoOption("--init"));
        }
        if output.frame != FrameDump::None || output.buffer {
            return Err(CliError::CliTakesNoOption("--dump-frame/--dump-buffer"));
        }
        return Ok(Invocation::Run(Options {
            core_dir: raw.core_dir,
            mode: Mode::Cli(CliOptions {
                file: raw.file,
                size: raw.size.unwrap_or((80, 24)),
                connect: raw.connect,
            }),
        }));
    }

    if let Some(script) = raw.batch {
        if raw.file.is_some() {
            return Err(CliError::BatchTakesNoFile);
        }
        if raw.panic_after_start {
            return Err(CliError::PanicNeedsTui);
        }
        return Ok(Invocation::Run(Options {
            core_dir: raw.core_dir,
            mode: Mode::Batch(BatchOptions {
                script,
                init: raw.init,
                size: raw.size.unwrap_or((80, 24)),
                output,
            }),
        }));
    }

    if raw.init.is_some() {
        return Err(CliError::InitNeedsHeadless);
    }
    if output.frame != FrameDump::None || output.buffer {
        return Err(CliError::DumpNeedsHeadless);
    }
    if raw.connect && raw.file.is_some() {
        return Err(CliError::CliTakesNoOption("--connect with FILE"));
    }
    Ok(Invocation::Run(Options {
        core_dir: raw.core_dir,
        mode: Mode::Tui(TuiOptions {
            file: raw.file,
            panic_after_start: raw.panic_after_start,
            connect: raw.connect,
        }),
    }))
}

fn collect_args(args: &[String]) -> Result<RawArgs, CliError> {
    let mut raw = RawArgs {
        daemon: false,
        connect: false,
        batch: None,
        cli: false,
        query: None,
        eval: None,
        load: Vec::new(),
        size: None,
        json: false,
        file: None,
        core_dir: None,
        dump_frame: FrameDump::None,
        dump_buffer: false,
        init: None,
        panic_after_start: false,
    };

    let mut index = 0;
    while index < args.len() {
        match args[index].as_str() {
            "--daemon" => raw.daemon = true,
            "--connect" => raw.connect = true,
            "--batch" => raw.batch = Some(path_value(args, &mut index, "--batch")?),
            "--cli" => raw.cli = true,
            "--query" => raw.query = Some(value(args, &mut index, "--query")?),
            "--eval" => raw.eval = Some(value(args, &mut index, "--eval")?),
            "--load" => raw.load.push(path_value(args, &mut index, "--load")?),
            "--size" => raw.size = Some(size_value(&value(args, &mut index, "--size")?)?),
            "--json" => raw.json = true,
            "--core" => raw.core_dir = Some(path_value(args, &mut index, "--core")?),
            "--init" => raw.init = Some(path_value(args, &mut index, "--init")?),
            "--dump-frame" | "--dump-frame=text" => raw.dump_frame = FrameDump::Text,
            "--dump-frame=ansi" => raw.dump_frame = FrameDump::Ansi,
            "--dump-buffer" => raw.dump_buffer = true,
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

fn value(args: &[String], index: &mut usize, option: &'static str) -> Result<String, CliError> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or(CliError::MissingValue(option))
}

fn size_value(spec: &str) -> Result<(u16, u16), CliError> {
    let (width, height) = spec
        .split_once('x')
        .or_else(|| spec.split_once('X'))
        .ok_or(CliError::BadSize)?;
    let width = width.parse().map_err(|_| CliError::BadSize)?;
    let height = height.parse().map_err(|_| CliError::BadSize)?;
    Ok((width, height))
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
    println!("       zako --daemon               run the shared session daemon");
    println!("       zako --cli [FILE]           headless REPL on a local session");
    println!("       zako --cli --connect        REPL against the running daemon");
    println!("       zako --connect              TUI attached to the running daemon");
    println!("       zako --query PATH [opts]    one-shot frame/version/buffer query");
    println!("       zako --eval SRC [opts]      one-shot eval");
    println!("       zako --load FILE [opts]     one-shot eval of FILE");
    println!("       zako --batch FILE           load the core and a Scheme test file");
    println!();
    println!("options:");
    println!("  --daemon        run the single-session local daemon");
    println!("  --connect       connect to the running daemon instead of starting a local session");
    println!("  --cli           REPL: :frame, :version, :eval, :quit; a bare line is eval");
    println!("  --query PATH    version, snapshot-version, frame, buffer/ID/text");
    println!("  --eval SRC      evaluate one expression, print its value");
    println!("  --load FILE     evaluate Scheme file(s) as one (begin ...) form; repeatable");
    println!("  --size WxH      session frame size (default 80x24)");
    println!("  --json          compact JSON for --query");
    println!("  --dump-frame[=text|ansi]  headless: print the final frame (plain/colored)");
    println!("  --dump-buffer   headless: print the final buffer contents");
    println!("  --init FILE     headless: load a user init file before the session");
    println!("  --core DIR      load the Scheme core from DIR instead of searching");
    println!("  --panic         TUI only: panic after the first frame (terminal restore test)");
    println!();
    println!(
        "keys: C-x C-f open, C-x C-s save, C-x C-c quit, M-x commands, C-c h i manual, F10/C-q force quit"
    );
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
                    connect: false,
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
                connect: false,
            })
        );
        assert_eq!(
            parse(&["--panic", "--batch", "t.scm"]),
            Err(CliError::PanicNeedsTui)
        );
        assert_eq!(
            parse(&["--batch", "k.scm", "--panic"]),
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
    fn missing_option_values_are_reported() {
        assert_eq!(parse(&["--batch"]), Err(CliError::MissingValue("--batch")));
        assert_eq!(parse(&["--core"]), Err(CliError::MissingValue("--core")));
        assert_eq!(parse(&["--init"]), Err(CliError::MissingValue("--init")));
    }

    #[test]
    fn core_override_is_carried_without_touching_the_environment() {
        let Invocation::Run(options) =
            parse(&["--core", "lisp/core", "--batch", "keys.scm"]).unwrap()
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
        let Mode::Batch(batch) = mode(&["--batch", "k.scm", "--dump-frame=ansi"]) else {
            panic!("expected batch");
        };
        assert_eq!(batch.output.frame, FrameDump::Ansi);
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
        let Mode::Batch(batch) = mode(&["--batch", "k.scm", "--init", "init.scm"]) else {
            panic!("expected batch");
        };
        assert_eq!(batch.init, Some(PathBuf::from("init.scm")));
    }

    #[test]
    fn cli_is_a_local_session() {
        assert_eq!(
            mode(&["--cli", "notes.scm"]),
            Mode::Cli(CliOptions {
                file: Some(PathBuf::from("notes.scm")),
                size: (80, 24),
                connect: false,
            })
        );
        assert_eq!(
            parse(&["--cli", "--batch", "t.scm"]),
            Err(CliError::ConflictingModes)
        );
        assert_eq!(
            parse(&["--cli", "--dump-frame"]),
            Err(CliError::CliTakesNoOption("--dump-frame/--dump-buffer"))
        );
    }

    #[test]
    fn size_is_carried_by_headless_modes() {
        let Mode::Cli(cli) = mode(&["--cli", "--size", "120x40"]) else {
            panic!("expected cli");
        };
        assert_eq!(cli.size, (120, 40));
        let Mode::Batch(batch) = mode(&["--batch", "t.scm", "--size", "120x40"]) else {
            panic!("expected batch");
        };
        assert_eq!(batch.size, (120, 40));
    }

    #[test]
    fn one_shot_query_and_eval() {
        let Mode::OneShot(query) = mode(&["--query", "state", "--json"]) else {
            panic!("expected one-shot");
        };
        assert_eq!(query.action, OneShotAction::Query("state".to_string()));
        assert!(query.json);
        assert_eq!(query.size, (80, 24));

        let Mode::OneShot(eval) = mode(&["--eval", "(+ 1 2)", "--size", "100x30"]) else {
            panic!("expected one-shot");
        };
        assert_eq!(eval.action, OneShotAction::Eval("(+ 1 2)".to_string()));
        assert_eq!(eval.size, (100, 30));
    }

    #[test]
    fn one_shot_mode_is_exclusive_and_validates_size() {
        assert_eq!(
            parse(&["--query", "state", "--eval", "(+ 1 2)"]),
            Err(CliError::QueryAndEval)
        );
        assert_eq!(
            parse(&["--query", "state", "--batch", "t.scm"]),
            Err(CliError::ConflictingModes)
        );
        assert_eq!(
            parse(&["--query", "state", "--size", "wide"]),
            Err(CliError::BadSize)
        );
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
