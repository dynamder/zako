//! Regression tests for daemon lifecycle issues (#18, #23, #25, #29, #48, #49, #70, #71, #72).

#![allow(unused_imports)]

#[path = "support.rs"]
#[allow(dead_code)]
mod support;

#[path = "issues_support/mod.rs"]
mod issues_support;

#[path = "issues_daemon_support/mod.rs"]
mod daemon_support;

use daemon_support::*;
use issues_support::{root, run_command_with_timeout};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};
use zako_protocol::{
    Client, ClientEnvelope, ClientMessage, ClientRole, QueryResult, RemoteClient, ServerMessage,
    SessionId,
};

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
    let client = connect(&daemon.endpoint, ClientRole::Cli);
    client.send(ClientMessage::Attach {
        role: ClientRole::Tui,
        cwd: root(),
        name: "second-tui".to_string(),
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut status = None;
    while Instant::now() < deadline {
        match client.recv_timeout(Duration::from_millis(50)) {
            Some(ServerMessage::Status(text)) => {
                status = Some(text);
                break;
            }
            Some(_) => {}
            None => {}
        }
    }
    let status = status.expect("rejected TUI Attach did not report a Status");
    assert!(
        status.contains("only one TUI"),
        "unexpected rejection status: {status}"
    );

    client.send(ClientMessage::Eval {
        id: 1,
        source: "(+ 1 2)".to_string(),
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        match client.recv_timeout(Duration::from_millis(50)) {
            Some(ServerMessage::Reply { id: 1, .. }) | Some(ServerMessage::Status(_)) => return,
            Some(_) => {}
            None => {}
        }
        if client.is_stopped() {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "a rejected TUI Attach left a zombie connection: a later Eval got no reply and the \
             socket stayed open (Probe still works). Expected the rejection to close the \
             connection"
        );
    }
}

#[test]
fn issue_23_deep_nesting_fails_cleanly() {
    let source = format!("{}1{}", "(".repeat(1500), ")".repeat(1500));
    let mut command = zako();
    command
        .args(["--eval", &source])
        .env("STEEL_HOME", root().join("target/steel-home"));
    let output = run_command_with_timeout(
        &mut command,
        "issue23-deep-nesting",
        Duration::from_secs(30),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !stderr.contains("overflowed its stack"),
        "deep source aborted the editor instead of returning an error:\n{stderr}"
    );
    let code = output.status.code();
    assert!(
        matches!(code, Some(0) | Some(1)),
        "deep source did not fail cleanly (exit {code:?}):\n{stderr}"
    );
}
