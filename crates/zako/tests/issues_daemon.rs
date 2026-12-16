//! Regression tests for daemon lifecycle issues (#18, #23, #25, #29, #48, #49, #70, #71, #72).

#[path = "support.rs"]
#[allow(dead_code)]
mod support;

#[path = "issues_support/mod.rs"]
mod issues_support;

#[path = "issues_daemon_support/mod.rs"]
mod daemon_support;

use daemon_support::*;
use issues_support::{root, run_command_with_timeout};
use std::fs;
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use zako_protocol::{
    Client, ClientEnvelope, ClientMessage, ClientRole, QueryResult, ServerMessage, SessionId,
};

fn ready_file(label: &str) -> PathBuf {
    let path = root()
        .join("target")
        .join(format!("issues-{label}-{}.ready", std::process::id()));
    let _ = fs::remove_file(&path);
    path
}

fn wait_for_file(path: &Path, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while !path.is_file() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for eval barrier {}",
            path.display()
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn issue_18_unattached_evals_do_not_end_the_session() {
    let mut daemon = TestDaemon::start(&root(), "18");
    let mut stream = TcpStream::connect(daemon.address()).expect("connect raw client");
    for id in 0..6u64 {
        let envelope = ClientEnvelope {
            session: SessionId(0),
            client: None,
            body: ClientMessage::Eval {
                id,
                source: "(+ 1 2)".to_string(),
            },
        };
        let _ = send_raw(&mut stream, &envelope);
    }
    assert!(
        !daemon.wait_exit(Duration::from_secs(5)),
        "daemon exited after six Eval frames from a connection that never attached; \
         expected each message to be rejected while the session stays alive. daemon log:\n{}",
        daemon.log()
    );
    let pid = zako_protocol::probe_daemon(&daemon.endpoint)
        .expect("daemon must still answer a liveness probe");
    assert_eq!(pid, daemon.pid());
}

#[test]
fn issue_25_killing_the_cli_context_keeps_the_client_usable() {
    let mut command = zako();
    command.current_dir(root()).arg("--cli");
    isolate(&mut command, "25");
    let output = run_with_stdin(
        command,
        "(%buffer-kill (%current-buffer))\n\
         (buffer-name (%current-buffer))\n\
         (string-append \"ALIVE:\" (buffer-name (%current-buffer)))\n\
         :quit\n",
        "issue-25-cli",
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stdout.contains("ALIVE:"),
        "killing the CLI eval context wedged the client: later buffer operations fail with \
         'no such buffer' instead of recovering.\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}

#[test]
fn issue_29_oversized_eval_reply_does_not_hang_the_client() {
    let daemon = TestDaemon::start(&root(), "29");
    let client = connect(&daemon.endpoint, ClientRole::Cli);
    client.send(ClientMessage::Eval {
        id: 1,
        source: "(make-string 67200000 #\\x)".to_string(),
    });
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        match client.recv_timeout(Duration::from_millis(100)) {
            Some(ServerMessage::Reply {
                id: 1,
                result: QueryResult::Error(_),
            }) => break,
            Some(ServerMessage::Reply { id: 1, result }) => {
                panic!("oversized Eval reply was delivered instead of a protocol error: {result:?}")
            }
            Some(_) | None => {}
        }
        if client.is_stopped() {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "client hung after an oversized Eval reply: no reply and no EOF within 8s, so the \
             daemon writer thread died silently"
        );
    }
    let pid = zako_protocol::probe_daemon(&daemon.endpoint)
        .expect("daemon must still answer a liveness probe");
    assert_eq!(pid, daemon.pid());
    let deadline = Instant::now() + Duration::from_secs(3);
    while !client.is_stopped() {
        assert!(
            Instant::now() < deadline,
            "oversized reply did not close the connection/remove the route"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn issue_48_reattach_after_detach_is_not_a_zombie() {
    let daemon = TestDaemon::start(&root(), "48");
    let client = connect(&daemon.endpoint, ClientRole::Cli);
    client.send(ClientMessage::Detach);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        match client.recv_timeout(Duration::from_millis(50)) {
            Some(ServerMessage::Detached) => break,
            Some(_) => {}
            None => assert!(Instant::now() < deadline, "no Detached reply"),
        }
    }

    client.send(ClientMessage::Attach {
        role: ClientRole::Cli,
        cwd: root(),
        name: "reattach".to_string(),
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match client.recv_timeout(Duration::from_millis(50)) {
            Some(ServerMessage::Attached { .. }) => return,
            Some(_) => {}
            None => {}
        }
        if client.is_stopped() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "re-attaching on the same connection after Detach was silently ignored: no \
             Attached reply and the connection stayed open (Probe still works). Expected a \
             working attach or a clean close"
        );
    }
}

#[test]
fn issue_49_quit_interrupts_a_spinning_eval() {
    let mut daemon = TestDaemon::start(&root(), "49");
    let tui = connect(&daemon.endpoint, ClientRole::Tui);
    let cli = connect(&daemon.endpoint, ClientRole::Cli);
    cli.send(ClientMessage::Eval {
        id: 1,
        source: "(let loop () (loop))".to_string(),
    });
    std::thread::sleep(Duration::from_millis(500));
    tui.send(ClientMessage::Quit);
    assert!(
        daemon.wait_exit(Duration::from_secs(5)),
        "Quit while an eval is spinning did not stop the session: the daemon is still running \
         with the endpoint held. daemon log:\n{}",
        daemon.log()
    );
}

#[test]
fn tui_quit_during_a_large_eval_source_ends_the_session() {
    let mut daemon = TestDaemon::start(&root(), "large-source-quit");
    let tui = connect(&daemon.endpoint, ClientRole::Tui);
    let cli = connect(&daemon.endpoint, ClientRole::Cli);
    let mut source = " ".repeat(25 * 1024 * 1024);
    source.push_str("(let loop () (loop))");
    cli.send(ClientMessage::Eval { id: 1, source });
    std::thread::sleep(Duration::from_millis(250));
    tui.send(ClientMessage::Quit);
    assert!(
        daemon.wait_exit(Duration::from_secs(8)),
        "a TUI Quit arriving while the owner handled a large eval source was dropped; daemon \
         log:\n{}",
        daemon.log()
    );
}

#[test]
fn issue_70_reattach_does_not_leak_private_buffers() {
    let daemon = TestDaemon::start(&root(), "70");
    let client = connect(&daemon.endpoint, ClientRole::Cli);
    let before = eval_usize(&client, 1, "(vector-length (%buffer-list))");
    for _ in 0..5 {
        client.send(ClientMessage::Attach {
            role: ClientRole::Cli,
            cwd: root(),
            name: "again".to_string(),
        });
    }
    let after = eval_usize(&client, 2, "(vector-length (%buffer-list))");
    assert_eq!(
        after, before,
        "every repeated Attach created a new private context buffer: the visible buffer count \
         grew from {before} to {after}"
    );
}

#[test]
fn issue_71_unattached_quit_does_not_end_the_session() {
    let mut daemon = TestDaemon::start(&root(), "71");
    let mut stream = TcpStream::connect(daemon.address()).expect("connect raw client");
    let _ = send_raw(
        &mut stream,
        &ClientEnvelope {
            session: SessionId(0),
            client: None,
            body: ClientMessage::Quit,
        },
    );
    assert!(
        !daemon.wait_exit(Duration::from_secs(3)),
        "daemon exited after an unattached Quit; expected the message to be rejected while the \
         session stays alive. daemon log:\n{}",
        daemon.log()
    );
    let pid = zako_protocol::probe_daemon(&daemon.endpoint)
        .expect("daemon must still answer a liveness probe");
    assert_eq!(pid, daemon.pid());
}

#[test]
fn issue_72_rejected_tui_reattach_is_not_a_zombie() {
    let daemon = TestDaemon::start(&root(), "72");
    let _tui = connect(&daemon.endpoint, ClientRole::Tui);
    let mut stream = TcpStream::connect(daemon.address()).expect("connect raw client");
    let _ = send_raw(
        &mut stream,
        &ClientEnvelope {
            session: SessionId(0),
            client: None,
            body: ClientMessage::Attach {
                role: ClientRole::Tui,
                cwd: root(),
                name: "second-tui".to_string(),
            },
        },
    );
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("set timeout");
    let envelope: zako_protocol::ServerEnvelope =
        zako_protocol::transport::read_frame(&mut stream).expect("read rejection status");
    let status = match envelope.body {
        ServerMessage::Status(status) => status,
        other => panic!("rejected TUI Attach did not report a Status: {other:?}"),
    };
    assert!(
        status.contains("only one TUI"),
        "unexpected rejection status: {status}"
    );

    let _ = send_raw(
        &mut stream,
        &ClientEnvelope {
            session: SessionId(0),
            client: None,
            body: ClientMessage::Eval {
                id: 1,
                source: "(+ 1 2)".to_string(),
            },
        },
    );
    let mut byte = [0u8; 1];
    match std::io::Read::read(&mut stream, &mut byte) {
        Ok(0) => {}
        Ok(_) => panic!("a rejected TUI connection received more data instead of EOF"),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            panic!("a rejected TUI connection stayed open without being closed: {error}");
        }
        Err(_) => {}
    }
}

#[test]
fn issue_23_deep_nesting_fails_cleanly() {
    let boundary = |depth: usize| format!("{}42{}", "(begin ".repeat(depth), ")".repeat(depth));

    let mut command = zako();
    command
        .args(["--eval", &boundary(1024)])
        .env("STEEL_HOME", root().join("target/steel-home"));
    let output = run_command_with_timeout(
        &mut command,
        "issue23-boundary-1024",
        Duration::from_secs(30),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "1024-level input was rejected:\n{stderr}"
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "42");

    for depth in [1025usize, 1500] {
        let mut command = zako();
        command
            .args(["--eval", &boundary(depth)])
            .env("STEEL_HOME", root().join("target/steel-home"));
        let output = run_command_with_timeout(
            &mut command,
            &format!("issue23-deep-{depth}"),
            Duration::from_secs(30),
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !stderr.contains("overflowed its stack"),
            "deep source aborted the editor instead of returning an error:\n{stderr}"
        );
        assert_eq!(
            output.status.code(),
            Some(1),
            "{depth}-level input did not fail cleanly:\n{stderr}"
        );
        assert!(
            stderr.contains(&format!("source nests {depth} levels deep")),
            "{depth}-level input was not rejected by the depth cap:\n{stderr}"
        );
    }
}

#[test]
fn issue_23_dynamic_eval_and_load_respect_the_depth_cap() {
    let boundary = |depth: usize| format!("{}42{}", "(begin ".repeat(depth), ")".repeat(depth));
    let accepted = format!("(eval-string \"{}\")", boundary(1024));
    let mut command = zako();
    command
        .args(["--eval", &accepted])
        .env("STEEL_HOME", root().join("target/steel-home"));
    let output = run_command_with_timeout(
        &mut command,
        "issue23-dynamic-1024",
        Duration::from_secs(30),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "1024-level dynamic eval was rejected:\n{stderr}"
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "42");

    let rejected = format!("(eval-string \"{}\")", boundary(1025));
    let mut command = zako();
    command
        .args(["--eval", &rejected])
        .env("STEEL_HOME", root().join("target/steel-home"));
    let output = run_command_with_timeout(
        &mut command,
        "issue23-dynamic-1025",
        Duration::from_secs(30),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("overflowed its stack"),
        "deep dynamic eval aborted the editor:\n{stderr}"
    );
    assert_eq!(
        output.status.code(),
        Some(1),
        "1025-level dynamic eval did not fail cleanly:\n{stderr}"
    );
    assert!(
        stderr.contains("source nests 1025 levels deep"),
        "1025-level dynamic eval was not rejected by the depth cap:\n{stderr}"
    );

    let daemon = TestDaemon::start(&root(), "23-dynamic");
    let client = connect(&daemon.endpoint, ClientRole::Cli);
    let deep_eval =
        "(eval-string (string-append (make-string 50000 #\\() \"1\" (make-string 50000 #\\))))";
    let text = match try_eval(&client, 1, deep_eval) {
        Ok(text) | Err(text) => text,
    };
    assert!(
        text.contains("source nests 50000 levels deep"),
        "dynamic eval-string bypassed the depth cap: {text}"
    );

    let deep_file = root()
        .join("target")
        .join(format!("issue23-deep-{}.scm", std::process::id()));
    std::fs::write(
        &deep_file,
        format!("{}1{}", "(".repeat(50000), ")".repeat(50000)),
    )
    .expect("write deep fixture");
    let path = deep_file.to_string_lossy().replace('\\', "/");
    for (id, source) in [
        (2, format!("(load \"{path}\")")),
        (3, format!("(load-scheme-file \"{path}\")")),
        (4, format!("(require \"{path}\")")),
    ] {
        let text = match try_eval(&client, id, &source) {
            Ok(text) | Err(text) => text,
        };
        assert!(
            text.contains("source nests 50000 levels deep"),
            "{source} bypassed the depth cap: {text}"
        );
    }
    let _ = std::fs::remove_file(&deep_file);

    assert_eq!(eval(&client, 5, "(eval-string \"(+ 1 2)\")"), "3");
    let pid = zako_protocol::probe_daemon(&daemon.endpoint)
        .expect("daemon must still answer a liveness probe");
    assert_eq!(pid, daemon.pid());
}

#[test]
fn issue_23_reader_prefixes_do_not_overflow_the_depth_guard() {
    let file = root()
        .join("target")
        .join(format!("issue23-prefixes-{}.scm", std::process::id()));
    for prefix in ["'", "`"] {
        fs::write(&file, format!("{}1", prefix.repeat(100_000))).expect("write prefix fixture");
        let mut command = zako();
        command
            .args(["--load", file.to_string_lossy().as_ref()])
            .env("STEEL_HOME", root().join("target/steel-home"));
        let output =
            run_command_with_timeout(&mut command, "issue23-prefix-load", Duration::from_secs(30));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !stderr.contains("overflowed its stack"),
            "prefix {prefix:?} aborted the editor:\n{stderr}"
        );
        assert_eq!(
            output.status.code(),
            Some(1),
            "prefix {prefix:?} did not fail cleanly:\n{stderr}"
        );
        assert!(
            stderr.contains("source nests 100000 levels deep"),
            "prefix {prefix:?} was not rejected by the depth cap:\n{stderr}"
        );
    }
    let _ = fs::remove_file(&file);

    let daemon = TestDaemon::start(&root(), "23-prefixes");
    let client = connect(&daemon.endpoint, ClientRole::Cli);
    let text = match try_eval(
        &client,
        1,
        "(eval-string (string-append (make-string 100000 #\\') \"1\"))",
    ) {
        Ok(text) | Err(text) => text,
    };
    assert!(
        text.contains("source nests 100000 levels deep"),
        "dynamic eval-string bypassed the prefix depth cap: {text}"
    );
    let text = match try_eval(
        &client,
        2,
        "(eval-string (string-append (make-string 100000 #\\`) \"1\"))",
    ) {
        Ok(text) | Err(text) => text,
    };
    assert!(
        text.contains("source nests 100000 levels deep"),
        "dynamic eval-string bypassed the backtick depth cap: {text}"
    );
    assert_eq!(eval(&client, 3, "(+ 1 2)"), "3");
    let pid = zako_protocol::probe_daemon(&daemon.endpoint)
        .expect("daemon must still answer a liveness probe");
    assert_eq!(pid, daemon.pid());
}

#[test]
fn raw_eval_primitives_are_guarded() {
    let deep_file = root()
        .join("target")
        .join(format!("issue23-raw-deep-{}.scm", std::process::id()));
    fs::write(
        &deep_file,
        format!("{}1{}", "(".repeat(50_000), ")".repeat(50_000)),
    )
    .expect("write deep fixture");
    let path = deep_file.to_string_lossy().replace('\\', "/");

    let script = root()
        .join("target")
        .join(format!("issue23-raw-script-{}.scm", std::process::id()));
    fs::write(
        &script,
        "(%raw-eval-string (string-append (make-string 50000 #\\() \"1\" (make-string 50000 #\\))))\n",
    )
    .expect("write raw eval script");
    let mut command = zako();
    command
        .args(["--load", script.to_string_lossy().as_ref()])
        .env("STEEL_HOME", root().join("target/steel-home"));
    let output = run_command_with_timeout(&mut command, "raw-eval-script", Duration::from_secs(30));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("overflowed its stack"),
        "raw eval-string aborted the editor:\n{stderr}"
    );
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("source nests 50000 levels deep"),
        "raw eval-string bypassed the depth cap:\n{stderr}"
    );

    let daemon = TestDaemon::start(&root(), "23-raw");
    let client = connect(&daemon.endpoint, ClientRole::Cli);
    for (id, source) in [
        (
            1,
            "(%raw-eval-string (string-append (make-string 50000 #\\() \"1\" (make-string 50000 #\\))))".to_string(),
        ),
        (2, format!("(%raw-load \"{path}\")")),
        (
            3,
            "(%raw-eval-string (string-append (make-string 100000 #\\') \"1\"))".to_string(),
        ),
    ] {
        let text = match try_eval(&client, id, &source) {
            Ok(text) | Err(text) => text,
        };
        assert!(
            text.contains("source nests")
                && (text.contains("50000 levels deep") || text.contains("100000 levels deep")),
            "{source} bypassed the depth cap: {text}"
        );
    }
    assert_eq!(eval(&client, 4, "(+ 1 2)"), "3");
    let pid = zako_protocol::probe_daemon(&daemon.endpoint)
        .expect("daemon must still answer a liveness probe");
    assert_eq!(pid, daemon.pid());

    let _ = fs::remove_file(&deep_file);
    let _ = fs::remove_file(&script);
}

#[test]
fn require_builtin_and_reader_entries_are_guarded() {
    let script = root()
        .join("target")
        .join(format!("issue23-require-guard-{}.scm", std::process::id()));
    let deep = "(string-append (make-string 100000 #\\') \"1\")";
    for (label, source) in [
        (
            "require-base",
            format!("(require-builtin steel/base)\n(eval-string {deep})\n"),
        ),
        (
            "require-meta",
            format!("(require-builtin steel/meta)\n(eval-string {deep})\n"),
        ),
        ("global-read-bang", format!("(read! {deep})\n")),
        (
            "global-read",
            format!("(read (open-input-string {deep}))\n"),
        ),
    ] {
        fs::write(&script, source).expect("write guard fixture");
        let mut command = zako();
        command
            .args(["--load", script.to_string_lossy().as_ref()])
            .env("STEEL_HOME", root().join("target/steel-home"));
        let output = run_command_with_timeout(&mut command, label, Duration::from_secs(30));
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !stderr.contains("overflowed its stack"),
            "{label} aborted the editor:\n{stderr}"
        );
        assert_eq!(output.status.code(), Some(1), "{label}:\n{stderr}");
        assert!(
            stderr.contains("source nests 100000 levels deep"),
            "{label} did not report the depth guard error:\n{stderr}"
        );
    }
    let _ = fs::remove_file(&script);

    let daemon = TestDaemon::start(&root(), "23-require-builtin");
    let client = connect(&daemon.endpoint, ClientRole::Cli);
    for (id, module) in [(1, "steel/base"), (2, "steel/meta")] {
        let source = format!("(require-builtin {module})\n(eval-string {deep})");
        let text = match try_eval(&client, id, &source) {
            Ok(text) | Err(text) => text,
        };
        assert!(
            text.contains("source nests 100000 levels deep"),
            "daemon require-builtin {module} bypassed the depth guard: {text}"
        );
    }
    assert_eq!(eval(&client, 3, "(+ 1 2)"), "3");
    let pid = zako_protocol::probe_daemon(&daemon.endpoint)
        .expect("daemon must still answer a liveness probe");
    assert_eq!(pid, daemon.pid());
}

#[test]
fn tui_quit_interrupts_a_blocked_native_sleep() {
    let mut daemon = TestDaemon::start(&root(), "quit-sleep");
    let tui = connect(&daemon.endpoint, ClientRole::Tui);
    let cli = connect(&daemon.endpoint, ClientRole::Cli);
    let marker = ready_file("quit-sleep");
    let marker_scheme = marker.to_string_lossy().replace('\\', "/");
    cli.send(ClientMessage::Eval {
        id: 1,
        source: format!(
            "(begin (insert \"ready\") (save-buffer-to-file \"{marker_scheme}\") (%sleep-ms 15000))"
        ),
    });
    wait_for_file(&marker, Duration::from_secs(5));
    tui.send(ClientMessage::Quit);
    assert!(
        daemon.wait_exit(Duration::from_secs(2)),
        "Quit did not interrupt a blocked native sleep; daemon log:\n{}",
        daemon.log()
    );
    let _ = fs::remove_file(&marker);
}

#[test]
fn late_tui_attaches_and_quits_during_a_spinning_eval() {
    let mut daemon = TestDaemon::start(&root(), "late-tui");
    let cli = connect(&daemon.endpoint, ClientRole::Cli);
    let marker = ready_file("late-tui");
    let marker_scheme = marker.to_string_lossy().replace('\\', "/");
    cli.send(ClientMessage::Eval {
        id: 1,
        source: format!(
            "(begin (insert \"ready\") (save-buffer-to-file \"{marker_scheme}\") (let loop () (loop)))"
        ),
    });
    wait_for_file(&marker, Duration::from_secs(5));
    let tui = connect(&daemon.endpoint, ClientRole::Tui);
    tui.send(ClientMessage::Quit);
    assert!(
        daemon.wait_exit(Duration::from_secs(5)),
        "late TUI Quit did not stop the spinning session; daemon log:\n{}",
        daemon.log()
    );
    let _ = fs::remove_file(&marker);
}

#[test]
fn cli_eval_cannot_quit_the_daemon_session() {
    let mut daemon = TestDaemon::start(&root(), "cli-quit");
    let tui = connect(&daemon.endpoint, ClientRole::Tui);
    let cli = connect(&daemon.endpoint, ClientRole::Cli);
    for (id, source) in [
        (1, "(%quit!)"),
        (2, "(save-buffers-and-quit \"n\" '())"),
        (
            3,
            "(begin (insert \"modified\") (save-buffers-and-quit \"n\" '()))",
        ),
    ] {
        let error = try_eval(&cli, id, source).expect_err("cli eval must not quit the session");
        assert!(
            error.contains("quit is TUI-only"),
            "{source} was not rejected as TUI-only: {error}"
        );
        let pid = zako_protocol::probe_daemon(&daemon.endpoint)
            .expect("daemon must still answer a liveness probe");
        assert_eq!(pid, daemon.pid());
    }
    assert_eq!(eval(&cli, 4, "(+ 1 2)"), "3");
    for (id, topic, handler) in [
        (5, "quit-async-bang", "(%quit!)"),
        (6, "quit-async-save", "(save-buffers-and-quit \"n\" '())"),
    ] {
        let source = format!(
            "(begin (on-async '{topic} (lambda (_) {handler})) \
             (%post-async \"{topic}\" \"\") \"posted\")"
        );
        assert_eq!(eval(&cli, id, &source), "posted");
        std::thread::sleep(Duration::from_millis(200));
        let pid = zako_protocol::probe_daemon(&daemon.endpoint)
            .expect("async quit handler must not stop the daemon");
        assert_eq!(pid, daemon.pid());
        assert_eq!(eval(&cli, id + 100, "(+ 1 2)"), "3");
    }
    tui.send(ClientMessage::Quit);
    assert!(
        daemon.wait_exit(Duration::from_secs(5)),
        "TUI Quit still ends the session; daemon log:\n{}",
        daemon.log()
    );
}

#[test]
fn unattached_interrupt_returns_a_status() {
    let daemon = TestDaemon::start(&root(), "unattached-interrupt");
    let mut stream = TcpStream::connect(daemon.address()).expect("connect raw client");
    stream
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("set read timeout");
    send_raw(
        &mut stream,
        &ClientEnvelope {
            session: SessionId(0),
            client: None,
            body: ClientMessage::Interrupt,
        },
    )
    .expect("send interrupt");
    let envelope: zako_protocol::ServerEnvelope =
        zako_protocol::transport::read_frame(&mut stream).expect("read interrupt status");
    match envelope.body {
        ServerMessage::Status(message) => assert!(
            message.contains("attach before interrupting"),
            "unexpected status: {message}"
        ),
        other => panic!("unattached Interrupt did not report a Status: {other:?}"),
    }
    let pid = zako_protocol::probe_daemon(&daemon.endpoint)
        .expect("daemon must still answer a liveness probe");
    assert_eq!(pid, daemon.pid());
}
