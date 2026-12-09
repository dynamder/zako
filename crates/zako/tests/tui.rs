//! End-to-end TUI tests: a real ConPTY/pty, the session daemon, and CLI eval.
//!
//! The TUI process paints a real terminal; `vt100` turns its ANSI stream back
//! into a screen so the test can snapshot what a user would see.

mod support;

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use vt100::Parser;

use support::{root, zako_binary};

const WIDTH: u16 = 80;
const HEIGHT: u16 = 24;
const SNAPSHOT_DIR: &str = "lisp/tests/tui/snapshots";
const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
const EXIT_TIMEOUT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(25);

static NEXT_ENV: AtomicU64 = AtomicU64::new(0);

struct TestEnv {
    endpoint: String,
    home: PathBuf,
}

impl TestEnv {
    fn new() -> Self {
        let id = NEXT_ENV.fetch_add(1, Ordering::Relaxed);
        let home = root()
            .join("target")
            .join(format!("tui-env-{}-{id}", std::process::id()));
        fs::create_dir_all(&home).expect("create tui test home");
        Self {
            endpoint: "tcp://127.0.0.1:0".to_string(),
            home,
        }
    }

    fn configure(&self, command: &mut Command) {
        command
            .current_dir(root())
            .env("ZAKO_ENDPOINT", &self.endpoint);
        for (key, value) in self.isolated_paths() {
            command.env(key, value);
        }
    }

    fn configure_pty(&self, command: &mut CommandBuilder) {
        command.cwd(root());
        command.env("ZAKO_ENDPOINT", &self.endpoint);
        for (key, value) in self.isolated_paths() {
            command.env(key, value);
        }
    }

    fn isolated_paths(&self) -> [(&'static str, PathBuf); 5] {
        [
            ("APPDATA", self.config_dir()),
            ("XDG_CONFIG_HOME", self.config_dir()),
            ("LOCALAPPDATA", self.data_dir()),
            ("XDG_DATA_HOME", self.data_dir()),
            ("STEEL_HOME", self.steel_dir()),
        ]
    }

    fn config_dir(&self) -> PathBuf {
        self.home.join("config")
    }

    fn data_dir(&self) -> PathBuf {
        self.home.join("data")
    }

    fn steel_dir(&self) -> PathBuf {
        self.home.join("steel")
    }

    fn command_with_args<const N: usize>(&self, args: [&str; N]) -> Command {
        let mut command = Command::new(zako_binary());
        self.configure(&mut command);
        command.args(args);
        command
    }
}

/// One session daemon per test.
///
/// `eval` takes `&mut self`, so a test can have only one CLI eval in flight.
/// The owner thread serializes evals from different clients, but their arrival
/// order is not a test contract: sharing a daemon between tests makes the TUI
/// frame nondeterministic.
struct Daemon {
    env: TestEnv,
    child: Child,
}

impl Daemon {
    fn start() -> Self {
        let mut env = TestEnv::new();
        let log = env.home.join("daemon.log");
        let stderr = fs::File::create(&log).expect("create daemon log");
        let mut command = Command::new(zako_binary());
        env.configure(&mut command);
        command
            .arg("--daemon")
            .stdout(Stdio::null())
            .stderr(Stdio::from(stderr));
        let mut child = command.spawn().expect("spawn zako --daemon");
        env.endpoint = wait_for_endpoint(&mut child, &log);
        Self { env, child }
    }

    /// Runs one CLI eval and waits for the CLI process to receive the reply.
    fn eval(&mut self, source: &str) -> String {
        let output = self
            .env
            .command_with_args(["--eval", source, "--connect"])
            .output()
            .expect("run cli eval against the daemon");
        assert!(
            output.status.success(),
            "cli eval failed: {source}\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

struct Tui {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    writer: Box<dyn Write + Send>,
    screen: Arc<Mutex<Parser>>,
    raw: Arc<Mutex<Vec<u8>>>,
    _master: Box<dyn MasterPty + Send>,
}

impl Tui {
    fn start(daemon: &Daemon) -> Self {
        let pty = native_pty_system();
        let pair = pty
            .openpty(PtySize {
                rows: HEIGHT,
                cols: WIDTH,
                pixel_width: 0,
                pixel_height: 0,
            })
            .expect("open pseudo terminal");

        let mut command = CommandBuilder::new(zako_binary());
        command.arg("--connect");
        daemon.env.configure_pty(&mut command);
        let child = pair
            .slave
            .spawn_command(command)
            .expect("spawn zako --connect");
        drop(pair.slave);

        let screen = Arc::new(Mutex::new(Parser::new(HEIGHT, WIDTH, 0)));
        let raw = Arc::new(Mutex::new(Vec::new()));
        let mut reader = pair.master.try_clone_reader().expect("clone pty reader");
        let screen_reader = screen.clone();
        let raw_reader = raw.clone();
        std::thread::spawn(move || {
            let mut buffer = [0u8; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => {
                        screen_reader
                            .lock()
                            .expect("screen lock")
                            .process(&buffer[..count]);
                        raw_reader
                            .lock()
                            .expect("raw lock")
                            .extend_from_slice(&buffer[..count]);
                    }
                }
            }
        });
        let writer = pair.master.take_writer().expect("take pty writer");

        Self {
            child,
            writer,
            screen,
            raw,
            _master: pair.master,
        }
    }

    fn wait_for(&self, needle: &str) {
        let deadline = Instant::now() + STARTUP_TIMEOUT;
        loop {
            let contents = self.contents();
            if contents.contains(needle) {
                return;
            }
            if Instant::now() >= deadline {
                panic!(
                    "timed out waiting for {needle:?}\nscreen:\n{}\nraw tail:\n{}",
                    normalize(&contents),
                    self.raw_tail()
                );
            }
            std::thread::sleep(POLL);
        }
    }

    fn cursor(&self) -> (u16, u16) {
        let parser = self.screen.lock().expect("screen lock");
        parser.screen().cursor_position()
    }

    fn alternate_screen(&self) -> bool {
        let parser = self.screen.lock().expect("screen lock");
        parser.screen().alternate_screen()
    }

    fn contents(&self) -> String {
        self.screen.lock().expect("screen lock").screen().contents()
    }

    fn screen_text(&self) -> String {
        normalize(&self.contents())
    }

    fn snapshot(&self, name: &str) {
        let path = root().join(SNAPSHOT_DIR).join(format!("{name}.frame"));
        let actual = self.screen_text();
        if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
            fs::create_dir_all(path.parent().expect("snapshot parent"))
                .expect("create snapshot dir");
            fs::write(&path, &actual).expect("write snapshot");
            return;
        }
        let expected = match fs::read_to_string(&path) {
            Ok(text) => text.replace("\r\n", "\n"),
            Err(error) => panic!(
                "missing snapshot {}: {error}\nactual:\n{actual}\n\
                 run UPDATE_SNAPSHOTS=1 cargo test -p zako --test tui",
                path.display()
            ),
        };
        assert!(
            expected == actual,
            "snapshot mismatch: {}\n{}\n\
             run UPDATE_SNAPSHOTS=1 cargo test -p zako --test tui to refresh",
            path.display(),
            diff(&expected, &actual)
        );
    }

    fn quit(&mut self) {
        self.writer.write_all(b"\x11").expect("send C-q");
        self.writer.flush().expect("flush C-q");

        let deadline = Instant::now() + EXIT_TIMEOUT;
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => {
                    assert!(status.success(), "TUI exited with {status}");
                    break;
                }
                Ok(None) => {}
                Err(error) => panic!("wait for TUI: {error}"),
            }
            if Instant::now() >= deadline {
                panic!(
                    "TUI did not exit after C-q\nscreen:\n{}\nraw tail:\n{}",
                    self.screen_text(),
                    self.raw_tail()
                );
            }
            std::thread::sleep(POLL);
        }

        self.wait_for_raw(b"\x1b[?1049l");
        self.wait_for_raw(b"\x1b[?25h");
        let raw = self.raw.lock().expect("raw lock");
        let raw = String::from_utf8_lossy(&raw);
        assert!(!raw.contains("panicked at"), "TUI panicked:\n{raw}");
    }

    fn wait_for_raw(&self, needle: &[u8]) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if self
                .raw
                .lock()
                .expect("raw lock")
                .windows(needle.len())
                .any(|window| window == needle)
            {
                return;
            }
            if Instant::now() >= deadline {
                panic!(
                    "terminal never emitted {:?}\nraw tail:\n{}",
                    String::from_utf8_lossy(needle),
                    self.raw_tail()
                );
            }
            std::thread::sleep(POLL);
        }
    }

    fn raw_tail(&self) -> String {
        let raw = self.raw.lock().expect("raw lock");
        let start = raw.len().saturating_sub(2000);
        String::from_utf8_lossy(&raw[start..])
            .escape_debug()
            .to_string()
    }
}

impl Drop for Tui {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn wait_for_endpoint(child: &mut Child, log: &Path) -> String {
    let deadline = Instant::now() + STARTUP_TIMEOUT;
    loop {
        if let Some(endpoint) = read_endpoint(log) {
            return endpoint;
        }
        match child.try_wait() {
            Ok(Some(status)) => panic!("daemon exited with {status}\n{}", read_log(log)),
            Ok(None) => {}
            Err(error) => panic!("wait for daemon: {error}"),
        }
        if Instant::now() >= deadline {
            panic!("daemon never reported an endpoint\n{}", read_log(log));
        }
        std::thread::sleep(POLL);
    }
}

fn read_endpoint(log: &Path) -> Option<String> {
    let text = fs::read_to_string(log).ok()?;
    text.lines().find_map(|line| {
        line.trim()
            .strip_prefix("zako daemon listening on ")
            .map(str::to_string)
    })
}

fn read_log(log: &Path) -> String {
    fs::read_to_string(log)
        .unwrap_or_else(|error| format!("<cannot read {}: {error}>", log.display()))
}

fn normalize(contents: &str) -> String {
    let mut lines: Vec<&str> = contents
        .lines()
        .map(|line| line.trim_end_matches('\r').trim_end())
        .collect();
    while lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

fn diff(expected: &str, actual: &str) -> String {
    let mut report = String::new();
    let mut shown = 0;
    for (index, (expected, actual)) in expected.lines().zip(actual.lines()).enumerate() {
        if expected != actual && shown < 12 {
            report.push_str(&format!(
                "line {}:\n  expected {expected:?}\n  actual   {actual:?}\n",
                index + 1
            ));
            shown += 1;
        }
    }
    if expected.lines().count() != actual.lines().count() {
        report.push_str(&format!(
            "line count: expected {}, actual {}\n",
            expected.lines().count(),
            actual.lines().count()
        ));
    }
    report
}

#[test]
fn tui_shows_the_session_startup() {
    let daemon = Daemon::start();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");
    tui.wait_for("zako 0.1");
    assert_eq!(tui.cursor(), (0, 0), "point starts at the first cell");
    assert!(
        tui.alternate_screen(),
        "TUI did not enter the alternate screen"
    );
    tui.snapshot("startup");
    tui.quit();
}

#[test]
fn cli_eval_updates_the_tui_frame() {
    let mut daemon = Daemon::start();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");

    let fixture = root().join("target").join("tui-cli-eval.txt");
    fs::write(&fixture, "hello from cli\nsecond line\n").expect("write fixture");
    daemon.eval(
        "(begin (find-file \"target/tui-cli-eval.txt\") \
         (%session-focus-buffer! (current-buffer)))",
    );

    tui.wait_for("hello from cli");
    tui.wait_for("Opened tui-cli-eval.txt");
    let screen = tui.screen_text();
    assert!(
        screen.contains("tui-cli-eval.txt  Text"),
        "mode line missing:\n{screen}"
    );
    assert!(
        !screen.contains("*client-"),
        "CLI context buffer leaked into the TUI frame:\n{screen}"
    );
    tui.snapshot("cli-eval-opened");
    tui.quit();
    let _ = fs::remove_file(fixture);
}

#[test]
fn tui_quit_restores_the_terminal() {
    let daemon = Daemon::start();
    let mut tui = Tui::start(&daemon);
    tui.wait_for("*scratch*");
    assert!(
        tui.alternate_screen(),
        "TUI did not enter the alternate screen"
    );
    tui.quit();
}
