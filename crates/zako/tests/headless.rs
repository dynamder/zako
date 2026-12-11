//! End-to-end headless tests: load the Scheme core and replay key scripts.

mod support;

use std::path::{Path, PathBuf};
use std::process::Command;

use support::{root, zako_binary};

fn zako() -> Command {
    let mut command = Command::new(zako_binary());
    command.current_dir(root());
    command
}

struct Daemon {
    child: std::process::Child,
    endpoint: String,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Ask the daemon to pick a port and wait for it to report the real endpoint.
/// Pre-binding a port and handing it over races with other tests.
fn spawn_daemon() -> Daemon {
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

#[test]
fn scheme_core_tests_pass() {
    let output = zako()
        .args(["--batch", "lisp/tests/core-test.scm"])
        .output()
        .expect("run zako --batch");
    assert!(
        output.status.success(),
        "batch failed:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn scm_mode_tests_pass() {
    let output = zako()
        .args(["--batch", "lisp/tests/scm-test.scm"])
        .output()
        .expect("run zako --batch scm-test");
    assert!(
        output.status.success(),
        "scm tests failed:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn one_shot_eval_reports_errors() {
    let output = zako()
        .args(["--eval", "(car 1)"])
        .output()
        .expect("run failing eval");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("car expected"), "stderr: {stderr}");
}

fn python_command() -> Option<&'static str> {
    ["python3", "python", "py"].into_iter().find(|candidate| {
        Command::new(candidate)
            .arg("--version")
            .output()
            .map(|output| output.status.success())
            .unwrap_or(false)
    })
}

#[test]
fn missing_lsp_server_is_reported() {
    let home = root().join(format!("target/lsp-home-missing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let output = zako()
        .args([
            "--load",
            "lisp/tests/collab/harness.scm",
            "--load",
            "lisp/tests/collab/lsp-missing-server.scm",
        ])
        .env("ZAKO_LSP_HOME", &home)
        .env("ZAKO_LSP_COMMAND", "does-not-exist-zako-lsp")
        .env_remove("ZAKO_LSP_ARGS")
        .output()
        .expect("run missing-server session");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn lsp_session_covers_diagnostics_definition_and_hover() {
    let Some(python) = python_command() else {
        eprintln!("skipping LSP session: no Python interpreter");
        return;
    };
    let work = root().join("target/lsp-work");
    std::fs::create_dir_all(&work).expect("create lsp work dir");
    let sample = work.join("sample.scm");
    std::fs::write(&sample, "(define x 1)\n(display x)\n").expect("write sample");
    let home = root().join(format!("target/lsp-home-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);

    let output = zako()
        .args([
            "--load",
            "lisp/tests/collab/harness.scm",
            "--load",
            "lisp/tests/collab/lsp-session.scm",
        ])
        .env("ZAKO_LSP_HOME", &home)
        .env("ZAKO_LSP_COMMAND", python)
        .env("ZAKO_LSP_ARGS", "lisp/tests/fake-lsp.py")
        .output()
        .expect("run LSP session");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = std::fs::remove_file(&sample);
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn large_files_disable_highlighting() {
    let path = root().join("target/big-highlight.scm");
    let line = "(define (f) (+ x 1))\n";
    std::fs::write(&path, line.repeat(40_000)).expect("write big file");
    let output = zako()
        .args([
            "--load",
            "lisp/tests/collab/harness.scm",
            "--load",
            "lisp/tests/collab/big-highlight.scm",
        ])
        .output()
        .expect("run big file script");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = std::fs::remove_file(&path);
}

fn copy_dir_all(from: &std::path::Path, to: &std::path::Path) {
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

#[test]
fn core_override_is_used() {
    let id = std::process::id();
    let copy = root().join("target").join(format!("core-copy-{id}"));
    let _ = std::fs::remove_dir_all(&copy);
    copy_dir_all(&root().join("lisp/core"), &copy);
    let init = copy.join("init.scm");
    let source = std::fs::read_to_string(&init).expect("read init");
    let patched = source.replace(
        "(message \"zako 0.1  C-x C-f open  C-x C-s save  C-x C-c quit  M-x commands\")",
        "(message \"custom core loaded\")",
    );
    assert_ne!(source, patched, "startup message not found");
    std::fs::write(&init, patched).expect("write init");

    let output = zako()
        .arg("--core")
        .arg(&copy)
        .args(["--eval", "(current-message)"])
        .output()
        .expect("run custom core");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "custom core loaded"
    );
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = std::fs::remove_dir_all(&copy);
}

#[test]
fn distributed_binary_finds_core_next_to_itself() {
    let id = std::process::id();
    let dir = std::env::temp_dir().join(format!("zako-dist-{id}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create dist dir");
    let binary = dir.join(format!("zako{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(zako_binary(), &binary).expect("copy binary");
    copy_dir_all(&root().join("lisp/core"), &dir.join("lisp/core"));

    let output = Command::new(&binary)
        .current_dir(&dir)
        .env_remove("ZAKO_CORE_DIR")
        .args(["--eval", "(+ 1 2)"])
        .output()
        .expect("run distributed binary");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn quit_can_save_a_modified_buffer() {
    let file = root().join("target/session-unnamed-save.txt");
    let _ = std::fs::remove_file(&file);
    let output = zako()
        .args([
            "--load",
            "lisp/tests/collab/harness.scm",
            "--load",
            "lisp/tests/collab/a2d-quit-save-unnamed.scm",
        ])
        .output()
        .expect("run quit-save session");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(std::fs::read(&file).expect("saved file"), b"scratch");
    let _ = std::fs::remove_file(&file);
}

#[test]
fn init_file_is_loaded_in_headless_mode() {
    let id = std::process::id();
    let init = root().join(format!("target/init-loaded-{id}.scm"));
    std::fs::write(&init, "(message \"init loaded\")\n").expect("write init");
    let output = zako()
        .args(["--eval", "(current-message)", "--init"])
        .arg(&init)
        .output()
        .expect("run init-loaded session");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "init loaded"
    );
    let _ = std::fs::remove_file(&init);
}

#[test]
fn init_errors_are_visible_and_do_not_stop_startup() {
    let id = std::process::id();
    let init = root().join(format!("target/init-error-{id}.scm"));
    std::fs::write(&init, "(error \"boom\")\n").expect("write init");
    let output = zako()
        .args(["--eval", "(%frame-row 24)", "--init"])
        .arg(&init)
        .output()
        .expect("run init-error session");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("init error"), "stderr: {stderr}");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("init error:"),
        "stdout: {}",
        String::from_utf8_lossy(&output.stdout)
    );
    let _ = std::fs::remove_file(&init);
}

#[test]
fn missing_core_is_a_clear_error() {
    let id = std::process::id();
    let dir = std::env::temp_dir().join(format!("zako-no-core-{id}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let binary = dir.join(format!("zako{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(zako_binary(), &binary).expect("copy binary");
    let output = Command::new(&binary)
        .current_dir(&dir)
        .env("ZAKO_CORE_DIR", dir.join("no-such-core"))
        .args(["--eval", "(+ 1 2)"])
        .output()
        .expect("run copied binary");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("missing core entry point")
            || stderr.contains("missing core prelude")
            || stderr.contains("cannot find lisp/core"),
        "stderr: {stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn panic_requires_a_real_terminal() {
    let output = zako().arg("--panic").output().expect("run --panic");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("not a terminal; use --cli or --batch"),
        "stderr: {stderr}"
    );
}

#[test]
fn panic_is_rejected_in_headless_modes() {
    let output = zako()
        .args(["--panic", "--batch", "lisp/tests/core-test.scm"])
        .output()
        .expect("run --panic --batch");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("--panic only applies to the TUI"),
        "stderr: {stderr}"
    );
}

fn write_encoding_fixtures() {
    std::fs::write(root().join("target/encoding-crlf.txt"), b"one\r\ntwo\r\n")
        .expect("write crlf fixture");
    std::fs::write(
        root().join("target/encoding-gbk.txt"),
        [0xD6, 0xD0, 0xCE, 0xC4, b'\n'],
    )
    .expect("write gbk fixture");
    std::fs::write(
        root().join("target/encoding-utf16.txt"),
        [0xFF, 0xFE, 0x2D, 0x4E, 0x87, 0x65, 0x0A, 0x00],
    )
    .expect("write utf16 fixture");
}

fn run_encoding_roundtrip() {
    write_encoding_fixtures();
    let output = zako()
        .args([
            "--load",
            "lisp/tests/collab/harness.scm",
            "--load",
            "lisp/tests/collab/encoding-roundtrip.scm",
        ])
        .output()
        .expect("run encoding script");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn encoding_roundtrips_keep_bytes() {
    run_encoding_roundtrip();
    assert_eq!(
        std::fs::read(root().join("target/encoding-crlf.txt")).expect("read saved file"),
        b"one!\r\ntwo\r\n"
    );
    assert_eq!(
        std::fs::read(root().join("target/encoding-gbk.txt")).expect("read saved file"),
        [0xD6, 0xD0, 0xCE, 0xC4, b'!', b'\n']
    );
    assert_eq!(
        std::fs::read(root().join("target/encoding-utf16.txt")).expect("read saved file"),
        [0xFF, 0xFE, 0x2D, 0x4E, 0x87, 0x65, 0x21, 0x00, 0x0A, 0x00]
    );
    for file in [
        "target/encoding-crlf.txt",
        "target/encoding-gbk.txt",
        "target/encoding-utf16.txt",
    ] {
        let _ = std::fs::remove_file(root().join(file));
    }
}

#[test]
fn ansi_dump_emits_sgr() {
    let script = root().join("target/ansi-faces.scm");
    std::fs::write(
        &script,
        "(set-buffer (get-buffer-create \"*ansi*\"))\n(insert \"(define x 1) ; note\")\n(%redisplay)\n",
    )
    .expect("write ansi script");
    let output = zako()
        .arg("--batch")
        .arg(&script)
        .arg("--dump-frame=ansi")
        .output()
        .expect("run ansi dump");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("\u{1b}["), "no SGR in output: {text:?}");
    let _ = std::fs::remove_file(&script);
}

#[test]
fn cli_queries_and_evals_the_local_session() {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = zako()
        .arg("--cli")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn zako --cli");
    {
        let stdin = child.stdin.as_mut().expect("stdin");
        writeln!(stdin, ":version").expect("write");
        writeln!(stdin, "(+ 1 2)").expect("write");
        writeln!(stdin, ":quit").expect("write");
    }
    let output = child.wait_with_output().expect("wait for cli");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "cli failed:\n{stdout}\n{stderr}");
    assert!(stdout.contains("zako cli"), "missing banner:\n{stdout}");
    assert!(stdout.contains('3'), "eval result missing:\n{stdout}");
}

#[test]
fn one_shot_query_and_state_eval() {
    let output = zako()
        .args(["--eval", "(zako-state)"])
        .output()
        .expect("run --eval (zako-state)");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let state = String::from_utf8_lossy(&output.stdout);
    assert!(state.contains("buffers"), "no buffers: {state}");
    assert!(state.contains("windows"), "no windows: {state}");

    let output = zako()
        .args(["--query", "version"])
        .output()
        .expect("run --query version");
    assert!(output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .parse::<u64>()
            .is_ok(),
        "version is not a number: {}",
        String::from_utf8_lossy(&output.stdout)
    );

    let output = zako()
        .args(["--size", "40x10", "--query", "frame", "--json"])
        .output()
        .expect("run --query frame");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let frame: serde_json::Value = serde_json::from_slice(&output.stdout).expect("frame is JSON");
    assert_eq!(frame["size"], serde_json::json!([40, 10]));
}

#[test]
fn one_shot_eval_prints_the_value() {
    let output = zako()
        .args(["--eval", "(+ 20 22)"])
        .output()
        .expect("run --eval");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "42");
}

#[test]
fn cli_eval_uses_a_private_context_buffer() {
    use std::io::Write;
    use std::process::Stdio;

    let path = root().join("target/ai-context.txt");
    std::fs::write(&path, "hello\n").expect("write fixture");

    let mut child = zako()
        .args(["--cli", path.to_str().expect("utf8 path")])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn zako --cli");
    {
        let stdin = child.stdin.as_mut().expect("stdin");
        writeln!(stdin, "(insert \"AI\")").expect("write");
        writeln!(stdin, "(buffer-text (current-buffer))").expect("write");
        writeln!(stdin, "(buffer-text (find-buffer \"ai-context.txt\"))").expect("write");
        writeln!(stdin, "(buffer-name (current-buffer))").expect("write");
        writeln!(stdin, ":quit").expect("write");
    }
    let output = child.wait_with_output().expect("wait for cli");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "cli failed:\n{stdout}\n{stderr}");
    assert!(stdout.contains("AI"), "context insert missing:\n{stdout}");
    assert!(stdout.contains("hello"), "file buffer missing:\n{stdout}");
    assert!(
        stdout.contains(" *client-1*"),
        "context buffer name missing:\n{stdout}"
    );
    assert_eq!(
        std::fs::read_to_string(&path).expect("read fixture"),
        "hello\n",
        "CLI eval wrote into the visited file buffer"
    );
}

#[test]
fn daemon_serves_private_context_to_remote_clients() {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use zako_protocol::{
        Client, ClientMessage, ClientRole, QueryResult, RemoteClient, ServerMessage,
    };

    fn connect(endpoint: &str) -> Arc<RemoteClient> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match RemoteClient::connect(
                endpoint,
                ClientRole::Cli,
                root(),
                "test".to_string(),
                Arc::new(|| {}),
            ) {
                Ok(client) => return client,
                Err(error) => {
                    if Instant::now() >= deadline {
                        panic!("connect {endpoint}: {error}");
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }

    fn eval(client: &Arc<RemoteClient>, id: u64, source: &str) -> String {
        client.send(ClientMessage::Eval {
            id,
            source: source.to_string(),
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if Instant::now() >= deadline {
                panic!("timed out waiting for eval {id}");
            }
            match client.recv_timeout(Duration::from_millis(50)) {
                Some(ServerMessage::Reply {
                    id: reply_id,
                    result: QueryResult::Text(text),
                }) if reply_id == id => return text,
                Some(ServerMessage::Reply {
                    id: reply_id,
                    result: QueryResult::Error(error),
                }) if reply_id == id => panic!("eval error: {error}"),
                Some(_) | None => {}
            }
        }
    }

    let daemon = spawn_daemon();
    let endpoint = daemon.endpoint.clone();

    let first = connect(&endpoint);
    assert_eq!(
        eval(&first, 1, "(buffer-name (current-buffer))"),
        " *client-1*"
    );
    assert!(eval(&first, 2, "(insert \"AI\")").contains('2'));
    assert_eq!(eval(&first, 5, "(buffer-text (current-buffer))"), "AI");

    let second = connect(&endpoint);
    let visible = eval(&second, 3, "(map buffer-name (buffer-list))");
    assert!(visible.contains(" *client-2*"), "second context: {visible}");
    assert!(!visible.contains(" *client-1*"), "private leak: {visible}");

    first.send(ClientMessage::Detach);
    assert_eq!(eval(&second, 4, "(buffer-text (current-buffer))"), "");
}

#[test]
fn private_buffers_are_not_reachable_from_other_clients() {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use zako_protocol::{
        Client, ClientMessage, ClientRole, QueryResult, RemoteClient, ServerMessage,
    };

    fn connect(endpoint: &str) -> Arc<RemoteClient> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match RemoteClient::connect(
                endpoint,
                ClientRole::Cli,
                root(),
                "isolation-test".to_string(),
                Arc::new(|| {}),
            ) {
                Ok(client) => return client,
                Err(error) => {
                    if Instant::now() >= deadline {
                        panic!("connect {endpoint}: {error}");
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }

    fn try_eval(client: &Arc<RemoteClient>, id: u64, source: &str) -> Result<String, String> {
        client.send(ClientMessage::Eval {
            id,
            source: source.to_string(),
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if Instant::now() >= deadline {
                return Err(format!("timed out waiting for eval {id}"));
            }
            match client.recv_timeout(Duration::from_millis(50)) {
                Some(ServerMessage::Reply {
                    id: reply_id,
                    result: QueryResult::Text(text),
                }) if reply_id == id => return Ok(text),
                Some(ServerMessage::Reply {
                    id: reply_id,
                    result: QueryResult::Error(error),
                }) if reply_id == id => return Err(error),
                Some(_) | None => {}
            }
        }
    }

    fn eval(client: &Arc<RemoteClient>, id: u64, source: &str) -> String {
        try_eval(client, id, source).unwrap_or_else(|error| panic!("eval error: {error}"))
    }

    fn buffer_id(text: &str) -> u64 {
        text.trim().parse().expect("buffer id is a number")
    }

    let daemon = spawn_daemon();
    let endpoint = daemon.endpoint.clone();

    let owner = connect(&endpoint);
    eval(&owner, 1, "(insert \"TOPSECRET-A\")");
    assert_eq!(
        eval(&owner, 2, "(buffer-text (current-buffer))"),
        "TOPSECRET-A"
    );
    let secret = buffer_id(&eval(&owner, 3, "(%current-buffer)"));

    let intruder = connect(&endpoint);
    assert_eq!(
        eval(&intruder, 10, "(buffer-name (current-buffer))"),
        " *client-2*"
    );
    let own = buffer_id(&eval(&intruder, 11, "(%current-buffer)"));
    assert!(
        secret.abs_diff(own) <= 4,
        "owner buffer {secret} is outside the guessed range around {own}"
    );

    let listed = eval(
        &intruder,
        12,
        "(map (lambda (buffer) (string-append (buffer-name buffer) \"|\" (buffer-text buffer))) \
         (buffer-list))",
    );
    assert!(
        !listed.contains("client-1"),
        "private buffer is listed to another client: {listed}"
    );
    assert!(
        !listed.contains("TOPSECRET-A"),
        "private text is listed to another client: {listed}"
    );

    let mut readable = Vec::new();
    for id in own.saturating_sub(4)..=own.saturating_add(4) {
        let text = try_eval(&intruder, 100 + id, &format!("(%buffer-text {id})"));
        if let Ok(text) = text
            && text.contains("TOPSECRET-A")
        {
            readable.push((id, text));
        }
    }
    let kill = try_eval(&intruder, 200, &format!("(%buffer-kill {secret})"));

    assert!(
        readable.is_empty() && kill.is_err(),
        "client B (buffer {own}) reached client A's private buffer {secret}: \
         readable={readable:?}, kill={kill:?}"
    );
}

#[test]
fn daemon_interrupt_stops_a_running_eval() {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use zako_protocol::{
        Client, ClientMessage, ClientRole, QueryResult, RemoteClient, ServerMessage,
    };

    fn connect(endpoint: &str) -> Arc<RemoteClient> {
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            match RemoteClient::connect(
                endpoint,
                ClientRole::Cli,
                root(),
                "interrupt-test".to_string(),
                Arc::new(|| {}),
            ) {
                Ok(client) => return client,
                Err(error) => {
                    if Instant::now() >= deadline {
                        panic!("connect {endpoint}: {error}");
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        }
    }

    let daemon = spawn_daemon();
    let endpoint = daemon.endpoint.clone();
    let client = connect(&endpoint);

    client.send(ClientMessage::Eval {
        id: 1,
        source: "(let loop () (loop))".to_string(),
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut interrupted = false;
    while Instant::now() < deadline {
        client.interrupt();
        match client.recv_timeout(Duration::from_millis(100)) {
            Some(ServerMessage::Reply {
                id: 1,
                result: QueryResult::Error(message),
            }) => {
                assert!(
                    message.to_lowercase().contains("interrupt"),
                    "unexpected error: {message}"
                );
                interrupted = true;
                break;
            }
            Some(ServerMessage::Reply { id: 1, .. }) => {
                panic!("eval finished without being interrupted")
            }
            Some(_) | None => {}
        }
    }
    assert!(interrupted, "running eval was not interrupted");

    client.send(ClientMessage::Eval {
        id: 2,
        source: "(+ 1 2)".to_string(),
    });
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < deadline, "owner did not resume");
        match client.recv_timeout(Duration::from_millis(100)) {
            Some(ServerMessage::Reply {
                id: 2,
                result: QueryResult::Text(text),
            }) => {
                assert_eq!(text, "3");
                break;
            }
            Some(ServerMessage::Reply {
                id: 2,
                result: QueryResult::Error(error),
            }) => panic!("eval after interrupt failed: {error}"),
            Some(_) | None => {}
        }
    }
}

/// A collab fixture that must stay outside the workspace root. `cargo xtask`
/// pins `TMP`/`TEMP` inside `target/tmp`, so use the host temp it records.
fn outside_workspace_file(name: &str) -> PathBuf {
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

#[test]
fn collab_scheme_tests_pass() {
    let dir = root().join("lisp/tests/collab");
    let mut scripts: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("collab test dir")
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension().and_then(|ext| ext.to_str()) == Some("scm")
                && path.file_name().and_then(|name| name.to_str()) != Some("harness.scm"))
            .then_some(path)
        })
        .collect();
    scripts.sort();
    assert!(!scripts.is_empty(), "no collab tests");

    let python = python_command();
    let secret = outside_workspace_file(&format!("zako-collab-secret-{}.txt", std::process::id()));
    let secret_text = "ZAKO-COLLAB-SECRET-9f3c";
    std::fs::write(&secret, format!("{secret_text}\n")).expect("write secret fixture");

    let mut skipped = Vec::new();
    for script in scripts {
        let text = std::fs::read_to_string(&script).expect("read script");
        let needs_python = text.contains("test-lsp-start");
        if needs_python && python.is_none() {
            skipped.push(script.display().to_string());
            continue;
        }
        let mut command = zako();
        command
            .args([
                "--load",
                "lisp/tests/collab/harness.scm",
                "--load",
                script.to_str().expect("utf8 script"),
            ])
            .env("STEEL_HOME", root().join("target/steel-home"))
            .env("BUG_SECRET_PATH", &secret)
            .env("BUG_SECRET_TEXT", secret_text);
        if let Some(python) = python {
            command.env("BUG_PYTHON", python);
        }
        let output = command.output().expect("run collab script");
        assert!(
            output.status.success(),
            "{} failed:\n{}{}",
            script.display(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let _ = std::fs::remove_file(&secret);
    if !skipped.is_empty() {
        println!("skipped (no python): {}", skipped.join(", "));
    }
}
