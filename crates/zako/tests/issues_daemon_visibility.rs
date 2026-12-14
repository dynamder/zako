//! Regression tests for daemon visibility, protocol and CLI issues (#24, #38, #39, #57).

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
use std::time::Duration;
use zako_protocol::ClientRole;

const EVAL_TIMEOUT: Duration = Duration::from_secs(10);

#[test]
fn issue_24_private_buffer_is_invisible_through_every_primitive() {
    let daemon = TestDaemon::start(&root(), "24");
    let owner = connect(&daemon.endpoint, ClientRole::Cli);
    eval(&owner, 1, "(insert \"TOPSECRET\")");
    let secret = eval_usize(&owner, 2, "(%current-buffer)");
    eval(
        &owner,
        3,
        &format!("(%set-buffer-language! {secret} \"scheme\")"),
    );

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
            "%buffer-search-backward",
            format!("(%buffer-search-backward {secret} 9 \"TOP\" #t)"),
        ),
        (
            "%buffer-search-regexp-forward",
            format!("(%buffer-search-regexp-forward {secret} 0 \"TOP\" #t)"),
        ),
        (
            "%buffer-search-regexp-backward",
            format!("(%buffer-search-regexp-backward {secret} 9 \"TOP\" #t)"),
        ),
        (
            "%buffer-search-all",
            format!("(%buffer-search-all {secret} 0 9 \"TOP\" #t 10)"),
        ),
        (
            "%buffer-search-regexp-all",
            format!("(%buffer-search-regexp-all {secret} 0 9 \"TOP\" #t 10)"),
        ),
        (
            "%buffer-regexp-groups",
            format!("(%buffer-regexp-groups {secret} 0 9 \"(.*)\" #t)"),
        ),
        (
            "%query-run",
            format!("(%query-run {secret} \"highlights\" \"\" -1 -1)"),
        ),
        ("%injections", format!("(%injections {secret})")),
        ("%folds", format!("(%folds {secret})")),
        ("%textobjects", format!("(%textobjects {secret} 0)")),
        (
            "%textobject-at",
            format!("(%textobject-at {secret} 0 \"function\" #t)"),
        ),
        ("%symbols", format!("(%symbols {secret})")),
        ("%symbol-at", format!("(%symbol-at {secret} 0)")),
        ("%syntax-errors", format!("(%syntax-errors {secret})")),
        ("%language-id", format!("(%language-id {secret})")),
        (
            "%tree-indent-context",
            format!("(%tree-indent-context {secret} 0)"),
        ),
        ("%tree-node-range", format!("(%tree-node-range {secret} 0)")),
        (
            "%tree-node-parent",
            format!("(%tree-node-parent {secret} 0)"),
        ),
        ("%tree-node-kind", format!("(%tree-node-kind {secret} 0)")),
        (
            "%tree-forward-node",
            format!("(%tree-forward-node {secret} 0)"),
        ),
        (
            "%tree-backward-node",
            format!("(%tree-backward-node {secret} 0)"),
        ),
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
fn owner_private_context_is_hidden_from_lists_and_the_shared_window() {
    let daemon = TestDaemon::start(&root(), "private-window");
    let owner = connect(&daemon.endpoint, ClientRole::Cli);
    eval(&owner, 1, "(insert \"SECRET\")");

    let set_error = try_eval(
        &owner,
        2,
        "(%set-window-buffer! (car (window-list)) (%current-buffer))",
    )
    .expect_err("owner %set-window-buffer! accepted its private context");
    assert!(
        set_error.contains("shared window"),
        "unexpected %set-window-buffer! error: {set_error}"
    );

    let focus_error = try_eval(&owner, 3, "(%session-focus-buffer! (%current-buffer))")
        .expect_err("owner %session-focus-buffer! accepted its private context");
    assert!(
        focus_error.contains("shared window"),
        "unexpected %session-focus-buffer! error: {focus_error}"
    );

    eval(&owner, 4, "(%focus-buffer (%current-buffer))");
    assert_eq!(
        eval(&owner, 5, "(buffer-name (window-buffer (selected-window)))"),
        "*scratch*"
    );
    assert!(
        !eval(&owner, 6, "(%frame-snapshot)").contains("SECRET"),
        "private context reached the shared frame"
    );

    let listed = eval(&owner, 7, "(map buffer-name (buffer-list))");
    assert!(
        !listed.contains("client-"),
        "owner buffer-list exposed a private context: {listed}"
    );
    assert_eq!(
        eval(
            &owner,
            8,
            "(if (find-buffer (buffer-name (current-buffer))) \"found\" \"missing\")"
        ),
        "missing"
    );
}

#[test]
fn private_context_save_as_then_find_file_does_not_crash_the_daemon() {
    let file_name = format!("target/private-file-daemon-{}.txt", std::process::id());
    let path = root().join(&file_name);
    let _ = fs::remove_file(&path);
    let daemon = TestDaemon::start(&root(), "private-file-daemon");
    let owner = connect(&daemon.endpoint, ClientRole::Cli);
    eval(&owner, 1, "(insert \"secret\")");
    let secret = eval_usize(&owner, 2, "(%current-buffer)");

    let opened = eval(
        &owner,
        3,
        &format!(
            "(begin (%buffer-save-as! {secret} (expand-file-name \"{file_name}\")) \
             (find-file \"{file_name}\") (buffer-name (current-buffer)))"
        ),
    );
    assert!(
        !opened.starts_with(" *client-"),
        "find-file reused a private context buffer: {opened}"
    );
    assert!(
        opened.starts_with("private-file-daemon-"),
        "find-file did not open the saved file in a shared buffer: {opened}"
    );
    assert_eq!(
        eval(&owner, 4, &format!("(%buffer-text {secret})")),
        "secret"
    );
    assert_eq!(eval(&owner, 5, "(+ 1 2)"), "3");
    let _ = fs::remove_file(&path);
}

#[test]
fn private_context_save_as_then_find_file_does_not_panic_one_shot_eval() {
    let file_name = format!("target/private-file-oneshot-{}.txt", std::process::id());
    let path = root().join(&file_name);
    let _ = fs::remove_file(&path);
    let source = format!(
        "(begin (insert \"secret\") \
         (%buffer-save-as! (current-buffer) (expand-file-name \"{file_name}\")) \
         (find-file \"{file_name}\") (buffer-name (current-buffer)))"
    );
    let mut command = zako();
    command
        .current_dir(root())
        .args(["--eval", source.as_str()]);
    isolate(&mut command, "private-file-oneshot");
    let output = run_command_with_timeout(&mut command, "private-file-oneshot", EVAL_TIMEOUT);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "one-shot eval crashed:\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        !stderr.contains("panicked") && !stderr.contains("session stopped"),
        "one-shot eval panicked:\n{stderr}"
    );
    let _ = fs::remove_file(&path);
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
