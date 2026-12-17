#![allow(dead_code)]
//! Regression tests for open daemon, transport and headless-mode issues.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use zako_protocol::{
    Client, ClientEnvelope, ClientMessage, ClientRole, QueryResult, RemoteClient, ServerMessage,
};

use crate::issues_support::root;
use crate::support;

const START_TIMEOUT: Duration = Duration::from_secs(20);
const EVAL_TIMEOUT: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(20);

pub fn zako() -> Command {
    Command::new(support::zako_binary())
}

pub fn isolated_home(label: &str) -> PathBuf {
    let home = root()
        .join("target")
        .join(format!("issues-daemon-{label}-{}", std::process::id()));
    fs::create_dir_all(&home).expect("create isolated home");
    home
}

pub fn isolate(command: &mut Command, label: &str) {
    let home = isolated_home(label);
    let config = home.join("config").join("zako");
    fs::create_dir_all(&config).expect("create isolated config dir");
    fs::write(config.join("init.scm"), "(set-box! *lsp-auto-start* #f)\n")
        .expect("write isolated init");
    command
        .env("APPDATA", home.join("config"))
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("LOCALAPPDATA", home.join("data"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("STEEL_HOME", root().join("target/steel-home"));
}

pub struct TestDaemon {
    pub child: Child,
    pub endpoint: String,
    pub log_path: PathBuf,
    home: PathBuf,
}

impl TestDaemon {
    pub fn start(cwd: &Path, label: &str) -> Self {
        Self::start_with_init(cwd, label, "(set-box! *lsp-auto-start* #f)\n", &[])
    }

    pub fn start_without_welcome(cwd: &Path, label: &str) -> Self {
        Self::start_with_init(
            cwd,
            label,
            "(set-welcome-page-enabled! #f)\n(set-box! *lsp-auto-start* #f)\n",
            &[],
        )
    }

    pub fn start_with_env(cwd: &Path, label: &str, envs: &[(&str, String)]) -> Self {
        Self::start_with_init(cwd, label, "(set-box! *lsp-auto-start* #f)\n", envs)
    }

    pub fn start_with_init(cwd: &Path, label: &str, init: &str, envs: &[(&str, String)]) -> Self {
        let logs = root().join("target/issues-logs");
        fs::create_dir_all(&logs).expect("create issues log dir");
        let log_path = logs.join(format!("daemon-{label}-{}.log", std::process::id()));
        let stderr = File::create(&log_path).expect("create daemon log");
        let mut command = zako();
        command
            .current_dir(cwd)
            .arg("--daemon")
            .env("ZAKO_ENDPOINT", "tcp://127.0.0.1:0")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(stderr);
        isolate(&mut command, label);
        let home = isolated_home(label);
        let config = home.join("config").join("zako");
        fs::create_dir_all(&config).expect("create issues config dir");
        fs::write(config.join("init.scm"), init).expect("write issues init");
        for (key, value) in envs {
            command.env(key, value);
        }
        let mut child = command.spawn().expect("spawn daemon");

        let deadline = Instant::now() + START_TIMEOUT;
        loop {
            if let Ok(text) = fs::read_to_string(&log_path)
                && let Some(endpoint) = text.lines().find_map(|line| {
                    line.trim()
                        .strip_prefix("zako daemon listening on ")
                        .map(str::to_string)
                })
            {
                return Self {
                    child,
                    endpoint,
                    log_path,
                    home,
                };
            }
            if let Ok(Some(status)) = child.try_wait() {
                panic!(
                    "daemon {label} exited with {status}:\n{}",
                    fs::read_to_string(&log_path).unwrap_or_default()
                );
            }
            assert!(
                Instant::now() < deadline,
                "daemon {label} did not report an endpoint"
            );
            std::thread::sleep(POLL);
        }
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    pub fn address(&self) -> &str {
        self.endpoint.strip_prefix("tcp://").expect("tcp endpoint")
    }

    pub fn wait_exit(&mut self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(POLL);
        }
    }

    pub fn log(&self) -> String {
        fs::read_to_string(&self.log_path).unwrap_or_default()
    }
}

impl Drop for TestDaemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = fs::remove_dir_all(&self.home);
    }
}

pub fn connect(endpoint: &str, role: ClientRole) -> Arc<RemoteClient> {
    let deadline = Instant::now() + START_TIMEOUT;
    loop {
        match RemoteClient::connect(
            endpoint,
            role,
            root(),
            "issue-test".to_string(),
            Arc::new(|| {}),
        ) {
            Ok(client) => return client,
            Err(error) => {
                assert!(
                    Instant::now() < deadline,
                    "connect {endpoint} as {role:?}: {error}"
                );
                std::thread::sleep(POLL);
            }
        }
    }
}

pub fn try_eval(client: &Arc<RemoteClient>, id: u64, source: &str) -> Result<String, String> {
    client.send(ClientMessage::Eval {
        id,
        source: source.to_string(),
    });
    let deadline = Instant::now() + EVAL_TIMEOUT;
    loop {
        if Instant::now() >= deadline {
            return Err(format!("timed out waiting for eval {id}"));
        }
        match client.recv_timeout(Duration::from_millis(50)) {
            Some(ServerMessage::Reply {
                id: reply_id,
                result,
            }) if reply_id == id => {
                return match result {
                    QueryResult::Text(text) => Ok(text),
                    QueryResult::Error(error) => Err(error),
                    other => Err(format!("unexpected eval reply: {other:?}")),
                };
            }
            Some(_) | None => {}
        }
    }
}

pub fn eval(client: &Arc<RemoteClient>, id: u64, source: &str) -> String {
    try_eval(client, id, source).unwrap_or_else(|error| panic!("eval {source:?} failed: {error}"))
}

pub fn eval_usize(client: &Arc<RemoteClient>, id: u64, source: &str) -> usize {
    eval(client, id, source)
        .trim()
        .parse()
        .unwrap_or_else(|error| panic!("eval {source:?} did not return a number: {error}"))
}

pub fn send_raw(stream: &mut TcpStream, envelope: &ClientEnvelope) -> std::io::Result<()> {
    let bytes = serde_json::to_vec(envelope).expect("serialize client envelope");
    stream.write_all(&(bytes.len() as u32).to_le_bytes())?;
    stream.write_all(&bytes)
}

/// Run a child that reads stdin to EOF, killing it once `timeout` expires.
pub fn run_with_stdin(mut command: Command, input: &str, label: &str) -> Output {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("{label}: spawn failed: {error}"));
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(input.as_bytes())
            .unwrap_or_else(|error| panic!("{label}: write stdin failed: {error}"));
    }
    let deadline = Instant::now() + EVAL_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(error) => panic!("{label}: wait failed: {error}"),
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{label} did not finish within {EVAL_TIMEOUT:?}");
        }
        std::thread::sleep(POLL);
    };
    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    if let Some(mut pipe) = child.stdout.take() {
        pipe.read_to_end(&mut stdout).expect("read stdout");
    }
    if let Some(mut pipe) = child.stderr.take() {
        pipe.read_to_end(&mut stderr).expect("read stderr");
    }
    Output {
        status,
        stdout,
        stderr,
    }
}
