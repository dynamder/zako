//! Shared harness for the TUI end-to-end tests.
//!
//! A daemon is a real child process; the TUI is a real child in a ConPTY/pty.
//! `vt100` recreates the screen from the ANSI stream so tests can assert and
//! snapshot what a user would see.

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use vt100::Parser;

use crate::support::{root, zako_binary};

const WIDTH: u16 = 80;
const HEIGHT: u16 = 24;
const STARTUP_TIMEOUT: Duration = Duration::from_secs(30);
const EXIT_TIMEOUT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(25);

const DSR_QUERY: [u8; 4] = *b"\x1b[6n";
const DSR_RESPONSE: [u8; 6] = *b"\x1b[1;1R";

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
            .env("ZAKO_ENDPOINT", &self.endpoint)
            .env("ZAKO_LSP_AUTOSTART", "0")
            .env_remove("NO_COLOR");
        for (key, value) in self.isolated_paths() {
            command.env(key, value);
        }
    }

    fn configure_pty(&self, command: &mut CommandBuilder) {
        command.cwd(root());
        command.env("ZAKO_ENDPOINT", &self.endpoint);
        command.env("ZAKO_LSP_AUTOSTART", "0");
        command.env_remove("NO_COLOR");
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
pub struct Daemon {
    env: TestEnv,
    child: Child,
}

impl Daemon {
    pub fn start() -> Self {
        Self::start_with_init(None)
    }

    pub fn start_without_welcome() -> Self {
        Self::start_with_init(Some("(set-welcome-page-enabled! #f)\n"))
    }

    fn start_with_init(init: Option<&str>) -> Self {
        let mut env = TestEnv::new();
        if let Some(source) = init {
            let config_dir = env.config_dir().join("zako");
            fs::create_dir_all(&config_dir).expect("create tui config dir");
            fs::write(config_dir.join("init.scm"), source).expect("write tui init");
        }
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
    pub fn eval(&mut self, source: &str) -> String {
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

pub struct Tui {
    child: Box<dyn portable_pty::Child + Send + Sync>,
    writer: Arc<Mutex<Box<dyn Write + Send>>>,
    screen: Arc<Mutex<Parser>>,
    raw: Arc<Mutex<Vec<u8>>>,
    _master: Box<dyn MasterPty + Send>,
}

impl Tui {
    pub fn start(daemon: &Daemon) -> Self {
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
        let writer = Arc::new(Mutex::new(
            pair.master.take_writer().expect("take pty writer"),
        ));
        let screen_reader = screen.clone();
        let raw_reader = raw.clone();
        let response_writer = writer.clone();
        std::thread::spawn(move || {
            let mut buffer = [0u8; 8192];
            let mut carry = Vec::new();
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
                        let mut chunk = carry.clone();
                        chunk.extend_from_slice(&buffer[..count]);
                        carry = chunk[chunk.len().saturating_sub(3)..].to_vec();
                        for _ in 0..count_occurrences(&chunk, &DSR_QUERY) {
                            let mut writer = response_writer.lock().expect("pty writer lock");
                            let _ = writer.write_all(&DSR_RESPONSE);
                            let _ = writer.flush();
                        }
                    }
                }
            }
        });

        Self {
            child,
            writer,
            screen,
            raw,
            _master: pair.master,
        }
    }

    pub fn wait_for(&self, needle: &str) {
        self.wait_until(&format!("screen to contain {needle:?}"), |contents| {
            contents.contains(needle)
        });
    }

    pub fn wait_for_absent(&self, needle: &str) {
        self.wait_until(&format!("screen to lose {needle:?}"), |contents| {
            !contents.contains(needle)
        });
    }

    pub fn wait_for_count(&self, needle: &str, count: usize) {
        self.wait_until(
            &format!("screen to contain {count} x {needle:?}"),
            |contents| contents.matches(needle).count() >= count,
        );
    }

    fn wait_until(&self, what: &str, predicate: impl Fn(&str) -> bool) {
        let deadline = Instant::now() + STARTUP_TIMEOUT;
        loop {
            let contents = self.contents();
            if predicate(&contents) {
                return;
            }
            if Instant::now() >= deadline {
                panic!(
                    "timed out waiting for {what}\nscreen:\n{}\nraw tail:\n{}",
                    normalize(&contents),
                    self.raw_tail()
                );
            }
            std::thread::sleep(POLL);
        }
    }

    pub fn send(&mut self, bytes: &[u8]) {
        let mut writer = self.writer.lock().expect("pty writer lock");
        writer.write_all(bytes).expect("write to pty");
        writer.flush().expect("flush pty");
    }

    pub fn cursor(&self) -> (u16, u16) {
        let parser = self.screen.lock().expect("screen lock");
        parser.screen().cursor_position()
    }

    pub fn cell_bg(&self, row: u16, col: u16) -> Option<vt100::Color> {
        let parser = self.screen.lock().expect("screen lock");
        parser.screen().cell(row, col).map(|cell| cell.bgcolor())
    }

    pub fn wait_for_cell_bg(&self, row: u16, col: u16, expected: vt100::Color) {
        self.wait_until(&format!("cell ({row},{col}) bg {expected:?}"), |_| {
            self.cell_bg(row, col) == Some(expected)
        });
    }

    pub fn wait_for_cursor(&self, row: u16, col: u16) {
        self.wait_until(&format!("cursor at ({row}, {col})"), |_| {
            self.cursor() == (row, col)
        });
    }

    pub fn alternate_screen(&self) -> bool {
        let parser = self.screen.lock().expect("screen lock");
        parser.screen().alternate_screen()
    }

    fn contents(&self) -> String {
        let parser = self.screen.lock().expect("screen lock");
        let screen = parser.screen();
        let (_, cols) = screen.size();
        screen.rows(0, cols).collect::<Vec<_>>().join("\n")
    }

    pub fn screen_text(&self) -> String {
        normalize(&self.contents())
    }

    pub fn quit(&mut self) {
        self.send(b"\x11\x11");
        self.wait_for_exit();
    }

    /// Wait for the TUI to exit after a force-quit sequence.
    pub fn wait_for_exit(&mut self) {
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

/// The child may ask for the cursor position (`ESC[6n`); a real terminal answers
/// on the input side, and ConPTY blocks the query until it gets a response.
fn count_occurrences(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .filter(|window| *window == needle)
        .count()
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
