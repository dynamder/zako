//! Regression tests for command/read-only issues (#43, #61, #62, #63, #64, #69, #73).

#[path = "issues_support/mod.rs"]
mod issues_support;

use std::fs::File;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use issues_support::{root, run_script};
use zako_core::{InputEvent, KeyInput, KeyKind};
use zako_protocol::{Client, ClientMessage, ClientRole, QueryResult, RemoteClient, ServerMessage};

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

fn spawn_daemon() -> Daemon {
    let log = root().join(format!("target/issues-daemon-{}.log", std::process::id()));
    let stderr = File::create(&log).expect("create daemon log");
    let mut child = issues_support::zako()
        .arg("--daemon")
        .env("ZAKO_ENDPOINT", "tcp://127.0.0.1:0")
        .env("STEEL_HOME", root().join("target/steel-home"))
        .stdout(Stdio::null())
        .stderr(stderr)
        .spawn()
        .expect("spawn daemon");
    let deadline = Instant::now() + Duration::from_secs(15);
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
            Instant::now() < deadline,
            "daemon did not report an endpoint"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn connect(endpoint: &str, role: ClientRole) -> Arc<RemoteClient> {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        match RemoteClient::connect(
            endpoint,
            role,
            root(),
            format!("test-{role:?}"),
            Arc::new(|| {}),
        ) {
            Ok(client) => return client,
            Err(error) => {
                assert!(Instant::now() < deadline, "connect {endpoint}: {error}");
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

fn send_key(client: &Arc<RemoteClient>, key: &str, kind: KeyKind) {
    client.send(ClientMessage::Input(InputEvent::Key(KeyInput {
        key: key.to_string(),
        kind,
    })));
}

fn wait_frame(tui: &Arc<RemoteClient>, needle: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for frame containing {needle:?}"
        );
        if let Some(ServerMessage::Frame(frame)) = tui.recv_timeout(Duration::from_millis(100)) {
            let minibuffer = frame
                .minibuffer_window
                .as_ref()
                .and_then(|window| window.lines.first())
                .map(|line| line.text.as_str())
                .unwrap_or("");
            let echo = frame
                .echo
                .as_ref()
                .map(|line| line.text.as_str())
                .unwrap_or("");
            if minibuffer.contains(needle) || echo.contains(needle) {
                return;
            }
        }
    }
}

fn send_eval(cli: &Arc<RemoteClient>, id: u64, source: &str) {
    cli.send(ClientMessage::Eval {
        id,
        source: source.to_string(),
    });
}

fn wait_eval(cli: &Arc<RemoteClient>, id: u64) -> String {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        assert!(Instant::now() < deadline, "timed out waiting for eval {id}");
        match cli.recv_timeout(Duration::from_millis(100)) {
            Some(ServerMessage::Reply {
                id: reply_id,
                result: QueryResult::Text(text),
            }) if reply_id == id => return text,
            Some(ServerMessage::Reply {
                id: reply_id,
                result: QueryResult::Error(error),
            }) if reply_id == id => panic!("eval {id} failed: {error}"),
            Some(_) | None => {}
        }
    }
}

#[test]
fn issue_43_read_only_kill_yank_state() {
    run_script("lisp/tests/issues/43-read-only-kill-yank-state.scm");
}

#[test]
fn issue_61_invalid_regexp_backreference() {
    run_script("lisp/tests/issues/61-invalid-regexp-backreference.scm");
}

#[test]
fn issue_62_sharp_s_case_preservation() {
    run_script("lisp/tests/issues/62-sharp-s-case-preservation.scm");
}

#[test]
fn issue_63_zero_width_eof_isearch_repeat() {
    run_script("lisp/tests/issues/63-zero-width-eof-isearch-repeat.scm");
}

#[test]
fn issue_64_read_only_command_state() {
    run_script("lisp/tests/issues/64-read-only-command-state.scm");
}

#[test]
fn issue_73_failed_yank_keeps_mark_unset() {
    run_script("lisp/tests/issues/73-failed-yank-keeps-mark.scm");
}

#[test]
fn issue_69_release_key_ignored() {
    run_script("lisp/tests/issues/69-key-kind-ignored.scm");
}

#[test]
fn issue_69_release_key_ignored_in_nested_loops() {
    let daemon = spawn_daemon();
    let cli = connect(&daemon.endpoint, ClientRole::Cli);
    let tui = connect(&daemon.endpoint, ClientRole::Tui);
    let release = |key: &str| send_key(&tui, key, KeyKind::Release);
    let press = |key: &str| send_key(&tui, key, KeyKind::Press);

    send_eval(
        &cli,
        1,
        "(let ((buffer (current-buffer)))
           (delete-region 0 (point-max))
           (insert \"abc\")
           (goto-char 1)
           (let ((result (read-from-minibuffer \"p: \" \"\")))
             (string-append result \"|\" (buffer-text buffer))))",
    );
    wait_frame(&tui, "p: ");
    release("x");
    press("a");
    release("y");
    press("Enter");
    assert_eq!(wait_eval(&cli, 1), "a|abc");

    send_eval(
        &cli,
        2,
        "(let ((buffer (current-buffer)))
           (delete-region 0 (point-max))
           (insert \"abc\")
           (goto-char 0)
           (isearch-forward)
           (string-append (number->string (point)) \"|\" (buffer-text buffer)))",
    );
    wait_frame(&tui, "I-search: ");
    release("z");
    press("b");
    press("Enter");
    assert_eq!(wait_eval(&cli, 2), "1|abc");

    send_eval(
        &cli,
        3,
        "(let ((buffer (current-buffer)))
           (delete-region 0 (point-max))
           (insert \"aa\")
           (goto-char 0)
           (run-command 'query-replace)
           (buffer-text buffer))",
    );
    wait_frame(&tui, "Query replace: ");
    press("a");
    press("Enter");
    wait_frame(&tui, "Query replace a with: ");
    press("b");
    press("Enter");
    wait_frame(&tui, "Query replacing");
    release("y");
    press("q");
    assert_eq!(wait_eval(&cli, 3), "aa");
}
