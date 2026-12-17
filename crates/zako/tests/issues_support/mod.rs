//! Helpers shared by the `issues_*` regression targets.
//!
//! Each target owns one feature area and one `#[test]` per open issue. A test
//! drives `zako` with a Scheme repro from `lisp/tests/issues/`; the helper keeps
//! every child bounded so a still-broken edge case fails instead of hanging CI.
#![allow(dead_code)]

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const DEFAULT_TIMEOUT: Duration = Duration::from_secs(90);
const POLL: Duration = Duration::from_millis(20);

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("canonical workspace root")
}

pub fn zako() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_zako"));
    command.current_dir(root());
    command.env("ZAKO_LSP_AUTOSTART", "0");
    command
}

pub fn test_python() -> Option<&'static str> {
    ["python3", "python", "py"].into_iter().find(|candidate| {
        Command::new(candidate)
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    })
}

fn is_inside(root: &Path, path: &Path) -> bool {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    path.starts_with(root)
}

/// A path that must stay outside the workspace, for fixtures a test should
/// never let the editor touch.
pub fn outside_workspace_path(name: &str) -> PathBuf {
    let root = root();
    let host = std::env::var_os("ZAKO_HOST_TEMP").map(PathBuf::from);
    host.into_iter()
        .chain(std::iter::once(std::env::temp_dir()))
        .find(|dir| !is_inside(&root, dir))
        .unwrap_or_else(|| panic!("no temp dir outside the workspace: set ZAKO_HOST_TEMP"))
        .join(name)
}

/// Load `harness.scm` plus `script` and require a zero exit status.
pub fn run_script(script: &str) {
    let output = run_command(script_command(script), &format!("script {script}"));
    assert!(
        output.status.success(),
        "{script} failed:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

pub fn script_command(script: &str) -> Command {
    let mut command = zako();
    command
        .args(["--load", "lisp/tests/harness.scm", "--load", script])
        .env("STEEL_HOME", root().join("target/steel-home"));
    let secret = outside_workspace_path(&format!("zako-issue-secret-{}.txt", std::process::id()));
    let _ = fs::write(&secret, "ZAKO-ISSUE-SECRET-9f3c\n");
    command
        .env("ZAKO_TEST_SECRET_PATH", &secret)
        .env("ZAKO_TEST_SECRET_TEXT", "ZAKO-ISSUE-SECRET-9f3c");
    if let Some(python) = test_python() {
        command.env("ZAKO_TEST_PYTHON", python);
    }
    command
}

/// Run a child to completion, killing it once `timeout` expires so a bug that
/// wedges the editor shows up as a test failure rather than a stuck CI job.
pub fn run_command(mut command: Command, label: &str) -> Output {
    run_command_with_timeout(&mut command, label, DEFAULT_TIMEOUT)
}

pub fn run_command_with_timeout(command: &mut Command, label: &str, timeout: Duration) -> Output {
    let logs = root().join("target/issues-logs");
    fs::create_dir_all(&logs).expect("create issues log dir");
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let stem = format!(
        "{}-{id}-{}",
        std::process::id(),
        label
            .chars()
            .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '-' })
            .collect::<String>()
    );
    let stdout_path = logs.join(format!("{stem}.stdout"));
    let stderr_path = logs.join(format!("{stem}.stderr"));
    command
        .stdin(Stdio::null())
        .stdout(File::create(&stdout_path).expect("create stdout log"))
        .stderr(File::create(&stderr_path).expect("create stderr log"));
    let mut child = command.spawn().expect("spawn zako");
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {}
            Err(error) => panic!("{label}: wait failed: {error}"),
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("{label} did not finish within {timeout:?}");
        }
        std::thread::sleep(POLL);
    };
    let output = Output {
        status,
        stdout: fs::read(&stdout_path).unwrap_or_default(),
        stderr: fs::read(&stderr_path).unwrap_or_default(),
    };
    let _ = fs::remove_file(&stdout_path);
    let _ = fs::remove_file(&stderr_path);
    output
}
