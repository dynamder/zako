use std::path::{Path, PathBuf};
use std::process::Command;

use crate::support::{root, zako_binary};

pub fn zako() -> Command {
    let mut command = Command::new(zako_binary());
    command.current_dir(root());
    command.env("ZAKO_LSP_AUTOSTART", "0");
    command
}

pub struct Daemon {
    child: std::process::Child,
    pub endpoint: String,
}

impl Daemon {
    /// True when the daemon process ended on its own within `timeout`.
    pub fn wait_exit(&mut self, timeout: std::time::Duration) -> bool {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            if matches!(self.child.try_wait(), Ok(Some(_))) {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Run a command that must finish on its own, killing it past `timeout`.
pub fn run_to_exit(command: &mut Command, timeout: std::time::Duration) -> std::process::Output {
    use std::process::Stdio;

    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn command");
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => return child.wait_with_output().expect("collect output"),
            Ok(None) => {}
            Err(error) => panic!("wait for command: {error}"),
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("command did not exit within {timeout:?}");
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// An endpoint in this platform's local transport form that nothing serves.
pub fn unused_endpoint() -> String {
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    if cfg!(windows) {
        format!(r"\\.\pipe\zako-test-{}-{nonce}", std::process::id())
    } else {
        std::env::temp_dir()
            .join(format!("zako-test-{}-{nonce}.sock", std::process::id()))
            .to_string_lossy()
            .into_owned()
    }
}

/// Ask the daemon to pick a port and wait for it to report the real endpoint.
/// Pre-binding a port and handing it over races with other tests.
pub fn spawn_daemon() -> Daemon {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    let id = NEXT.fetch_add(1, Ordering::SeqCst);
    let log = root()
        .join("target")
        .join(format!("daemon-test-{}-{id}.log", std::process::id()));
    let stderr = std::fs::File::create(&log).expect("create daemon log");
    let mut child = Command::new(zako_binary())
        .arg("--daemon")
        .env("ZAKO_ENDPOINT", "tcp://127.0.0.1:0")
        .env("ZAKO_LSP_AUTOSTART", "0")
        .stdout(std::process::Stdio::null())
        .stderr(stderr)
        .spawn()
        .expect("spawn daemon");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        if let Ok(text) = std::fs::read_to_string(&log)
            && let Some(endpoint) = text.lines().find_map(|line| {
                line.trim()
                    .strip_prefix("zako daemon listening on ")
                    .map(str::to_string)
            })
        {
            return Daemon { child, endpoint };
        }
        if let Ok(Some(status)) = child.try_wait() {
            panic!("daemon exited with {status}");
        }
        assert!(
            std::time::Instant::now() < deadline,
            "daemon did not report an endpoint"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

pub fn python_command() -> Option<&'static str> {
    ["python3", "python", "py"].into_iter().find(|candidate| {
        Command::new(candidate)
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    })
}

pub fn copy_dir_all(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).expect("create dir");
    for entry in std::fs::read_dir(from).expect("read dir") {
        let entry = entry.expect("dir entry");
        let target = to.join(entry.file_name());
        if entry.path().is_dir() {
            copy_dir_all(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).expect("copy file");
        }
    }
}

/// A fixture that must stay outside the workspace root. `cargo xtask` pins
/// `TMP`/`TEMP` inside `target/tmp`, so use the host temp it records.
pub fn outside_workspace_file(name: &str) -> PathBuf {
    let root = root();
    let host = std::env::var_os("ZAKO_HOST_TEMP").map(PathBuf::from);
    host.into_iter()
        .chain(std::iter::once(std::env::temp_dir()))
        .find(|dir| !is_inside(&root, dir))
        .unwrap_or_else(|| {
            panic!("no temp dir outside the workspace: set ZAKO_HOST_TEMP or run via cargo xtask")
        })
        .join(name)
}

fn is_inside(root: &Path, path: &Path) -> bool {
    let root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    path.starts_with(root)
}
