//! Regression tests for daemon visibility, protocol and CLI issues (#24, #38, #39, #57).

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
use std::fs;
use std::net::TcpStream;
use std::sync::Arc;
use std::time::{Duration, Instant};
use zako_protocol::{
    Client, ClientEnvelope, ClientMessage, ClientRole, QueryResult, RemoteClient, ServerMessage,
    SessionId,
};

const EVAL_TIMEOUT: Duration = Duration::from_secs(10);

#[test]
fn issue_24_private_buffer_is_invisible_through_every_primitive() {
    let daemon = TestDaemon::start(&root(), "24");
    let owner = connect(&daemon.endpoint, ClientRole::Cli);
    eval(&owner, 1, "(insert \"TOPSECRET\")");
    let secret = eval_usize(&owner, 2, "(%current-buffer)");

    let intruder = connect(&daemon.endpoint, ClientRole::Cli);
    assert!(
        try_eval(&intruder, 9, &format!("(%buffer-text {secret})")).is_err(),
        "sanity: the intruder should start unable to read buffer {secret}"
    );

    let probes = [
        (
            "%buffer-search-forward",
            format!("(%buffer-search-forward {secret} 0 \"TOP\" #t)"),
        ),
        (
            "%buffer-regexp-groups",
            format!("(%buffer-regexp-groups {secret} 0 9 \"(.*)\" #t)"),
        ),
        ("%tree-node-kind", format!("(%tree-node-kind {secret} 0)")),
        ("%syntax-errors", format!("(%syntax-errors {secret})")),
        (
            "%buffer-diagnostics-count",
            format!("(%buffer-diagnostics-count {secret})"),
        ),
        (
            "%set-mode-name!",
            format!("(%set-mode-name! {secret} \"PWNED\")"),
        ),
        (
            "%set-window-buffer!",
            format!("(%set-window-buffer! (car (window-list)) {secret})"),
        ),
    ];
    let mut leaks = Vec::new();
    for (index, (name, source)) in probes.iter().enumerate() {
        if let Ok(value) = try_eval(&intruder, 100 + index as u64, source) {
            leaks.push(format!("{name} -> {value}"));
        }
    }
    assert!(
        leaks.is_empty(),
        "client B (buffer {}) reached client A's private buffer {secret} through primitives \
         that should behave like a nonexistent id:\n{}",
        eval(&intruder, 200, "(%current-buffer)"),
        leaks.join("\n")
    );
}

#[test]
fn issue_38_killing_scratch_keeps_private_context_out_of_the_shared_window() {
    let daemon = TestDaemon::start(&root(), "38");
    let client = connect(&daemon.endpoint, ClientRole::Cli);
    eval(&client, 1, "(insert \"LIVESECRET\")");
    eval(&client, 2, "(%buffer-kill (%buffer-find \"*scratch*\"))");
    let window_buffer = eval(
        &client,
        3,
        "(buffer-name (window-buffer (selected-window)))",
    );
    let snapshot = eval(&client, 4, "(%frame-snapshot)");
    assert!(
        !window_buffer.starts_with(" *client-"),
        "killing *scratch* repointed the shared window to the killer's private context \
         {window_buffer:?}; expected a shared buffer"
    );
    assert!(
        !snapshot.contains("LIVESECRET"),
        "the shared frame shows the killer's private text:\n{snapshot}"
    );
}

#[test]
fn issue_39_connect_load_runs_the_client_cwd_file() {
    let fixture = root()
        .join("target")
        .join(format!("issues-39-{}", std::process::id()));
    let daemon_dir = fixture.join("daemon");
    let client_dir = fixture.join("client");
    fs::create_dir_all(&daemon_dir).expect("create daemon cwd");
    fs::create_dir_all(&client_dir).expect("create client cwd");
    fs::write(
        daemon_dir.join("x.scm"),
        "(error \"loaded-from-daemon-cwd\")\n",
    )
    .expect("write daemon file");
    fs::write(
        client_dir.join("x.scm"),
        "(error \"loaded-from-client-cwd\")\n",
    )
    .expect("write client file");

    let daemon = TestDaemon::start(&daemon_dir, "39");
    let mut command = zako();
    command
        .current_dir(&client_dir)
        .args(["--load", "x.scm", "--connect"])
        .env("ZAKO_ENDPOINT", &daemon.endpoint);
    isolate(&mut command, "39");
    let output = run_command_with_timeout(&mut command, "issue-39-load", EVAL_TIMEOUT);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("loaded-from-client-cwd"),
        "--load with --connect validated the client-cwd file but the daemon ran its own cwd file; \
         expected the client file to execute. stderr:\n{stderr}"
    );
}

#[test]
fn issue_57_size_applies_to_batch_and_cli() {
    let mut batch = zako();
    batch.current_dir(root()).args([
        "--size",
        "120x40",
        "--batch",
        "lisp/tests/issues/57-batch-frame-size.scm",
    ]);
    isolate(&mut batch, "57");
    let output = run_command_with_timeout(&mut batch, "issue-57-batch", EVAL_TIMEOUT);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "--batch ignored --size 120x40:\n{}",
        stderr
    );

    let mut cli = zako();
    cli.current_dir(root()).args(["--size", "120x40", "--cli"]);
    isolate(&mut cli, "57");
    let output = run_with_stdin(cli, "(%frame-size)\n:quit\n", "issue-57-cli");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stdout.contains("#(120 40)"),
        "--cli ignored --size 120x40; expected #(120 40).\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}
