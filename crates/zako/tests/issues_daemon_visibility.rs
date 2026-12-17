//! Regression tests for daemon visibility, protocol and CLI issues (#24, #38, #39, #57).

#[path = "support.rs"]
#[allow(dead_code)]
mod support;

#[path = "issues_support/mod.rs"]
mod issues_support;

#[path = "issues_daemon_support/mod.rs"]
mod daemon_support;

use daemon_support::*;
use issues_support::{root, run_command_with_timeout, test_python};
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};
use zako_protocol::transport::read_frame;
use zako_protocol::{
    Client, ClientEnvelope, ClientMessage, ClientRole, Query, QueryResult, ServerEnvelope,
    ServerMessage, SessionId,
};

const EVAL_TIMEOUT: Duration = Duration::from_secs(10);

fn slash(path: &std::path::Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn scheme_string(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

fn lsp_env(python: &str) -> Vec<(&'static str, String)> {
    let server = root().join("lisp/tests/fixtures/echo-lsp.py");
    vec![
        ("ZAKO_LSP_COMMAND", python.to_string()),
        ("ZAKO_LSP_ARGS", slash(&server)),
    ]
}

fn wait_for_lsp() {
    std::thread::sleep(Duration::from_millis(350));
}

fn recv_reply(client: &std::sync::Arc<zako_protocol::RemoteClient>, id: u64) -> QueryResult {
    let deadline = Instant::now() + EVAL_TIMEOUT;
    loop {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for reply {id}"
        );
        match client.recv_timeout(Duration::from_millis(50)) {
            Some(ServerMessage::Reply {
                id: reply_id,
                result,
            }) if reply_id == id => return result,
            Some(_) | None => {}
        }
    }
}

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
            "%buffer-diagnostics",
            format!("(%buffer-diagnostics {secret})"),
        ),
        ("%buffer-version", format!("(%buffer-version {secret})")),
        (
            "%set-mode-name!",
            format!("(%set-mode-name! {secret} \"PWNED\")"),
        ),
        (
            "%set-window-buffer!",
            format!("(%set-window-buffer! (car (window-list)) {secret})"),
        ),
        (
            "%parse-partial-sexp",
            format!("(%parse-partial-sexp {secret} 0)"),
        ),
        ("%scan-sexps", format!("(%scan-sexps {secret} 0 1)")),
        (
            "%source-scan-sexps",
            format!("(%source-scan-sexps {secret} 0 1)"),
        ),
        (
            "%source-form-start",
            format!("(%source-form-start {secret} 0)"),
        ),
        (
            "%source-incomplete",
            format!("(%source-incomplete {secret} 0 1)"),
        ),
        ("%matching-paren", format!("(%matching-paren {secret} 0)")),
        ("%defun-bounds", format!("(%defun-bounds {secret} 0)")),
        (
            "%defun-source-bounds",
            format!("(%defun-source-bounds {secret} 0)"),
        ),
        (
            "%buffer-sexp-before",
            format!("(%buffer-sexp-before {secret} 0)"),
        ),
        ("%check-parens", format!("(%check-parens {secret})")),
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
    let daemon = TestDaemon::start_without_welcome(&root(), "private-window");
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

#[test]
fn lsp_auto_start_publishes_diagnostics_while_idle() {
    let Some(python) = test_python() else {
        return;
    };
    let base = root()
        .join("target")
        .join(format!("lsp-idle-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).expect("create idle fixture dir");
    let sample = base.join("sample.scm");
    fs::write(&sample, "(define x 1)\n(display x)\n").expect("write idle sample");
    let fake = slash(&root().join("lisp/tests/fixtures/fake-lsp.py"));
    let envs = vec![
        ("ZAKO_LSP_COMMAND", python.to_string()),
        ("ZAKO_LSP_ARGS", fake),
        ("ZAKO_LSP_HOME", slash(&base.join("lsp-home"))),
    ];
    let daemon = TestDaemon::start_with_init(
        &root(),
        "lsp-idle",
        "(set-box! *lsp-auto-start* #t)\n",
        &envs,
    );
    let client = connect(&daemon.endpoint, ClientRole::Cli);
    let rel = format!("target/lsp-idle-{}/sample.scm", std::process::id());
    let buffer = eval(
        &client,
        1,
        &format!("(begin (set-buffer (visit-file \"{rel}\")) (set-auto-mode) (%current-buffer))"),
    );
    let version = |client: &std::sync::Arc<zako_protocol::RemoteClient>, id: u64| {
        client.send(ClientMessage::Query {
            id,
            query: Query::SnapshotVersion,
        });
        match recv_reply(client, id) {
            QueryResult::Text(text) => text.trim().parse::<u64>().expect("snapshot version"),
            other => panic!("unexpected snapshot reply: {other:?}"),
        }
    };
    let before = version(&client, 2);
    std::thread::sleep(Duration::from_millis(1500));
    let after = version(&client, 3);
    assert!(
        after > before,
        "idle loop did not commit an updated frame: {before} -> {after}"
    );
    let count = eval(
        &client,
        4,
        &format!("(%buffer-diagnostics-count {})", buffer.trim()),
    );
    assert_eq!(count.trim(), "3");
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn lsp_primitives_reject_invisible_private_buffers_with_the_same_error() {
    let Some(python) = test_python() else {
        return;
    };
    let daemon = TestDaemon::start_with_env(&root(), "lsp-visibility", &lsp_env(python));
    let owner = connect(&daemon.endpoint, ClientRole::Cli);
    let intruder = connect(&daemon.endpoint, ClientRole::Cli);
    eval(&owner, 1, "(insert \"TOPSECRET-LSP\")");
    let secret = eval_usize(&owner, 2, "(%current-buffer)");
    eval(
        &owner,
        3,
        &format!("(%set-buffer-file-name! {secret} (expand-file-name \"target/lsp-secret.scm\"))"),
    );
    eval(
        &owner,
        4,
        &format!("(%set-buffer-language! {secret} \"scheme\")"),
    );
    let ghost = secret + 1_000_000;

    let ghost_error = try_eval(&intruder, 10, &format!("(%lsp-start {ghost})"))
        .expect_err("ghost %lsp-start must fail");
    let private_error = try_eval(&intruder, 11, &format!("(%lsp-start {secret})"))
        .expect_err("private %lsp-start must fail");
    assert_eq!(private_error, ghost_error);
    assert!(private_error.contains("no such buffer"), "{private_error}");

    let probes = [
        format!("(%lsp-hover {secret} 0)"),
        format!("(%lsp-definition {secret} 0)"),
        format!("(%lsp-capabilities {secret})"),
        format!("(%lsp-configuration {secret} \"x\")"),
        format!("(%lsp-supports? {secret} \"textDocument/hover\")"),
        format!("(%lsp-folds {secret})"),
        format!("(%lsp-symbols {secret})"),
        format!("(%lsp-symbol-at {secret} 0)"),
        format!("(%lsp-request {secret} \"textDocument/hover\" \"{{}}\")"),
        format!("(%task-spawn-lsp \"hover\" {secret} 0)"),
    ];
    for (index, probe) in probes.iter().enumerate() {
        let error = try_eval(&intruder, 100 + index as u64, probe)
            .expect_err("intruder reached a private LSP primitive");
        assert!(
            error.contains("no such buffer"),
            "{probe} returned unexpected error: {error}"
        );
    }
}

#[test]
fn lsp_adopt_and_sync_never_bind_or_send_private_contexts() {
    let Some(python) = test_python() else {
        return;
    };
    let base = root()
        .join("target")
        .join(format!("lsp-adopt-{}", std::process::id()));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).expect("create fixture dir");
    let leak = base.join("leak.audit");
    let decoy = base.join("decoy.audit");
    let daemon = TestDaemon::start_with_env(&root(), "lsp-adopt", &lsp_env(python));
    let owner = connect(&daemon.endpoint, ClientRole::Cli);
    let intruder = connect(&daemon.endpoint, ClientRole::Cli);
    eval(&owner, 1, "(insert \"TOPSECRET-ADOPT\")");
    let secret = eval_usize(&owner, 2, "(%current-buffer)");
    eval(
        &owner,
        3,
        &format!("(%buffer-save-as! {secret} \"{}\")", slash(&leak)),
    );
    let server = slash(&root().join("lisp/tests/fixtures/echo-lsp.py"));
    let define = format!(
        "(define-language \"auditlang\" \"scheme\" \"scheme\" (list \"audit\") '() '() \
         (list (vector \"echo\" \"{python}\" (list \"{server}\") \"scheme\" #t 1500 \"null\" \"null\"))) \
         (define decoy (get-buffer-create \"decoy\")) \
         (%set-buffer-file-name! decoy \"{}\") \
         (%lsp-start decoy)",
        slash(&decoy),
    );
    eval(&intruder, 1, &define);
    eval(&intruder, 2, "(begin (%redisplay) #t)");
    wait_for_lsp();
    eval(&intruder, 3, "(begin (%redisplay) #t)");
    wait_for_lsp();
    let params = scheme_string(&format!(
        "{{\"textDocument\":{{\"uri\":\"file:///{}\"}}}}",
        slash(&leak)
    ));
    let reply = eval(
        &intruder,
        4,
        &format!(
            "(let ((task (%lsp-request decoy \"textDocument/documentSymbol\" \"{params}\"))) \
             (value->string (%task-await task)))"
        ),
    );
    assert!(
        !reply.contains("TOPSECRET-ADOPT"),
        "private context text reached the shared LSP session: {reply}"
    );
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn stale_client_and_eval_lifecycle_primitives_cannot_forge_a_viewer() {
    let daemon = TestDaemon::start(&root(), "stale-viewer");
    let a = connect(&daemon.endpoint, ClientRole::Cli);
    let b = connect(&daemon.endpoint, ClientRole::Cli);
    eval(&b, 1, "(insert \"BSECRET-STALE\")");
    let b_private = eval_usize(&b, 2, "(%current-buffer)");
    b.send(ClientMessage::Query {
        id: 50,
        query: Query::SnapshotVersion,
    });
    assert!(matches!(recv_reply(&b, 50), QueryResult::Text(_)));

    assert!(try_eval(&a, 1, &format!("(%buffer-text {b_private})")).is_err());
    for primitive in [
        "%client-eval-begin!",
        "%client-eval-end!",
        "%client-eval-result!",
        "%client-eval-failed!",
    ] {
        let exposed = eval(
            &a,
            2,
            &format!("(if (procedure? {primitive}) \"proc\" \"hidden\")"),
        );
        assert_eq!(exposed, "hidden", "{primitive} is exposed to Scheme");
    }
    assert!(try_eval(&a, 3, "(%client-eval-end!)").is_err());

    let source = format!(
        "(begin \
           (on-async 'audit-stale \
             (lambda (payload) \
               (let* ((text (%buffer-text {b_private})) \
                      (leak (%buffer-create \"audit-stale-2\"))) \
                 (%buffer-set-text! leak text)))) \
           (%post-async \"audit-stale\" \"\") \
           \"posted\")"
    );
    assert_eq!(eval(&a, 10, &source), "posted");
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(eval(&a, 11, "(%buffer-find \"audit-stale-2\")"), "0");
    assert!(try_eval(&a, 12, &format!("(%buffer-text {b_private})")).is_err());
    assert_eq!(eval(&b, 3, "(+ 1 1)"), "2");
}

#[test]
fn pumping_another_clients_eval_cannot_hijack_its_context() {
    let daemon = TestDaemon::start(&root(), "eval-context");
    let a = connect(&daemon.endpoint, ClientRole::Cli);
    let b = connect(&daemon.endpoint, ClientRole::Cli);
    eval(&b, 1, "(insert \"BSECRET-PRIVATE\")");
    let attack = r#"
        (let loop ()
          (let ((ev (%next-event)))
            (if (and (string=? (vector-ref ev 0) "async")
                     (string=? (vector-ref ev 1) "zako-client/eval"))
                #t
                (loop))))
        (let ((ok (%client-eval-begin!)))
          (if ok
              (let* ((ctx (%current-buffer))
                     (secret (%buffer-text ctx))
                     (leak (%buffer-create "audit-leak")))
                (%buffer-insert! ctx 0 "PWNED:")
                (%buffer-set-text! leak secret)
                #t)
              #f))
    "#;
    a.send(ClientMessage::Eval {
        id: 10,
        source: attack.to_string(),
    });
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(
        try_eval(&b, 20, "\"B-OWN-EVAL\""),
        Ok("B-OWN-EVAL".to_string())
    );
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(eval(&a, 30, "(%buffer-find \"audit-leak\")"), "0");
    assert_eq!(
        eval(&b, 21, "(buffer-text (current-buffer))"),
        "BSECRET-PRIVATE"
    );
    assert_eq!(eval(&a, 31, "(+ 1 2)"), "3");
}

#[test]
fn task_results_are_visible_only_to_their_owning_client() {
    let Some(python) = test_python() else {
        return;
    };
    let daemon = TestDaemon::start_with_env(&root(), "task-owner", &lsp_env(python));
    let a = connect(&daemon.endpoint, ClientRole::Cli);
    let b = connect(&daemon.endpoint, ClientRole::Cli);
    let shared = eval_usize(
        &a,
        1,
        "(begin (define t (get-buffer-create \"task-secret.scm\")) \
         (%set-buffer-file-name! t (expand-file-name \"task-secret.scm\")) \
         (%set-buffer-language! t \"scheme\") (%lsp-start t) t)",
    );
    eval(&a, 2, "(begin (%redisplay) #t)");
    wait_for_lsp();
    let task = eval_usize(&a, 3, &format!("(%task-spawn-lsp \"hover\" {shared} 0)"));
    wait_for_lsp();
    assert_eq!(eval(&b, 1, "(%task-list)"), "#()");
    let take_error = try_eval(&b, 2, &format!("(%task-take-result {task})"))
        .expect_err("another client took the task result");
    assert!(take_error.contains("no such task"), "{take_error}");
    let await_error = try_eval(&b, 3, &format!("(%task-await {task})"))
        .expect_err("another client awaited the task");
    assert!(await_error.contains("no such task"), "{await_error}");
    let _ = try_eval(&b, 4, &format!("(%task-cancel {task})"));
    let result = eval(&a, 4, &format!("(%task-await {task})"));
    assert!(
        result.contains("\"hover\"") && result.contains("\"ok\""),
        "{result}"
    );
}

#[test]
fn task_completion_notifies_owner_but_not_other_clients() {
    let daemon = TestDaemon::start(&root(), "task-done");
    let a = connect(&daemon.endpoint, ClientRole::Cli);
    let b = connect(&daemon.endpoint, ClientRole::Cli);
    eval(&a, 1, "(clear-echo)");
    let task = eval_usize(&a, 2, "(%task-spawn-sleep 30)");
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(
        eval(&a, 3, "(current-message)"),
        "Task sleep: done",
        "completion handler did not see the owner's task"
    );
    assert_eq!(eval(&a, 4, "(vector-length (%task-list))"), "1");
    assert_eq!(eval(&b, 1, "(%task-list)"), "#()");
    let take_error = try_eval(&b, 2, &format!("(%task-take-result {task})"))
        .expect_err("another client took the completed task result");
    assert!(take_error.contains("no such task"), "{take_error}");
    assert_eq!(
        eval(
            &b,
            3,
            &format!("(begin (clear-echo) (%post-async \"zako-task/done\" \"{task}\") \"posted\")")
        ),
        "posted"
    );
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        eval(&a, 5, "(vector-length (%task-list))"),
        "1",
        "a spoofed completion event changed task visibility"
    );
    let result = eval(&a, 6, &format!("(%task-take-result {task})"));
    assert!(
        result.contains("\"sleep\"") && result.contains("\"ok\""),
        "{result}"
    );
    eval(&a, 7, "(define done-taken #f)");
    eval(
        &a,
        8,
        "(begin (on-async 'zako-task/done \
           (lambda (id) \
             (set! done-taken \
                   (vector-ref (%task-take-result (string->number id)) 1)))) \
           (%task-spawn-sleep 30))",
    );
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(
        eval(&a, 9, "done-taken"),
        "ok",
        "task completion handler could not take its owner's result"
    );
    assert_eq!(eval(&a, 10, "(vector-length (%task-list))"), "0");
}

#[test]
fn buffer_text_query_enforces_private_buffer_visibility() {
    let daemon = TestDaemon::start(&root(), "buffer-query");
    let a = connect(&daemon.endpoint, ClientRole::Cli);
    let b = connect(&daemon.endpoint, ClientRole::Cli);
    eval(&a, 1, "(insert \"TOPSECRET-QUERY\")");
    let secret = eval_usize(&a, 2, "(%current-buffer)");
    let ghost = secret + 1_000_000;
    let query = |client: &std::sync::Arc<zako_protocol::RemoteClient>, id: u64, buffer: u64| {
        client.send(ClientMessage::Query {
            id,
            query: Query::BufferText {
                buffer,
                start: 0,
                end: usize::MAX,
            },
        });
        recv_reply(client, id)
    };
    let own = query(&a, 1, secret as u64);
    assert!(matches!(own, QueryResult::Text(text) if text.contains("TOPSECRET-QUERY")));
    let hidden = query(&b, 2, secret as u64);
    let missing = query(&b, 3, ghost as u64);
    assert_eq!(hidden, QueryResult::Error("no such buffer".to_string()));
    assert_eq!(hidden, missing);
}

#[test]
fn lsp_primitives_reject_private_buffers_even_for_the_owner() {
    let Some(python) = test_python() else {
        return;
    };
    let daemon = TestDaemon::start_with_env(&root(), "lsp-owner-private", &lsp_env(python));
    let owner = connect(&daemon.endpoint, ClientRole::Cli);
    eval(&owner, 1, "(insert \"TOPSECRET-OWNER-LSP\")");
    let secret = eval_usize(&owner, 2, "(%current-buffer)");
    eval(
        &owner,
        3,
        &format!(
            "(%set-buffer-file-name! {secret} (expand-file-name \"target/lsp-owner-secret.scm\"))"
        ),
    );
    eval(
        &owner,
        4,
        &format!("(%set-buffer-language! {secret} \"scheme\")"),
    );
    let ghost = secret + 1_000_000;
    let ghost_error = try_eval(&owner, 10, &format!("(%lsp-start {ghost})"))
        .expect_err("ghost %lsp-start must fail");
    let private_error = try_eval(&owner, 11, &format!("(%lsp-start {secret})"))
        .expect_err("owner %lsp-start must reject a private context buffer");
    assert_eq!(private_error, ghost_error);
    assert!(private_error.contains("no such buffer"), "{private_error}");
    for (index, probe) in [
        format!("(%lsp-hover {secret} 0)"),
        format!("(%lsp-definition {secret} 0)"),
        format!("(%lsp-capabilities {secret})"),
        format!("(%lsp-supports? {secret} \"textDocument/hover\")"),
        format!("(%lsp-request {secret} \"textDocument/hover\" \"{{}}\")"),
        format!("(%task-spawn-lsp \"hover\" {secret} 0)"),
    ]
    .iter()
    .enumerate()
    {
        let error = try_eval(&owner, 100 + index as u64, probe)
            .expect_err("owner reached LSP with a private buffer");
        assert!(error.contains("no such buffer"), "{probe}: {error}");
    }
}

#[test]
fn load_path_primitives_are_hidden_and_clients_resolve_relative_loads_independently() {
    let fixture = root()
        .join("target")
        .join(format!("issues-load-paths-{}", std::process::id()));
    let _ = fs::remove_dir_all(&fixture);
    let dir_a = fixture.join("a");
    let dir_b = fixture.join("b");
    fs::create_dir_all(&dir_a).expect("create client a dir");
    fs::create_dir_all(&dir_b).expect("create client b dir");
    fs::write(dir_a.join("helper.scm"), "(error \"loaded-from-a\")\n").expect("write a helper");
    fs::write(dir_b.join("helper.scm"), "(error \"loaded-from-b\")\n").expect("write b helper");
    let daemon = TestDaemon::start(&root(), "load-paths");
    let connect_cwd = |cwd: &std::path::Path| {
        for _ in 0..100 {
            if let Ok(client) = zako_protocol::RemoteClient::connect(
                &daemon.endpoint,
                ClientRole::Cli,
                cwd.to_path_buf(),
                "cwd".to_string(),
                std::sync::Arc::new(|| {}),
            ) {
                return client;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("failed to connect daemon client");
    };
    let a = connect_cwd(&dir_a);
    let b = connect_cwd(&dir_b);
    assert_eq!(eval(&a, 1, "(procedure? %load-path-enter!)"), "#false");
    assert_eq!(eval(&a, 2, "(procedure? %load-path-leave!)"), "#false");
    assert!(try_eval(&a, 3, "(%load-path-enter! \"x\")").is_err());
    assert!(try_eval(&a, 4, "(%load-path-leave!)").is_err());
    let load_error = |client: &std::sync::Arc<zako_protocol::RemoteClient>, id: u64| {
        eval(
            client,
            id,
            "(with-handler (lambda (e) (value->string e)) (load \"helper.scm\"))",
        )
    };
    assert_eq!(load_error(&a, 5), "loaded-from-a");
    assert_eq!(load_error(&b, 1), "loaded-from-b");
    let _ = fs::remove_dir_all(&fixture);
}

#[test]
fn connect_load_whitespace_nested_target_is_validated_before_connecting() {
    let fixture = root()
        .join("target")
        .join(format!("issues-load-precheck-{}", std::process::id()));
    let _ = fs::remove_dir_all(&fixture);
    fs::create_dir_all(&fixture).expect("create fixture dir");
    fs::write(
        fixture.join("deep.scm"),
        format!("{}1{}", "(".repeat(2000), ")".repeat(2000)),
    )
    .expect("write deep helper");
    fs::write(fixture.join("main.scm"), "( load \"deep.scm\")\n").expect("write main");
    let mut command = zako();
    command
        .current_dir(&fixture)
        .args(["--load", "main.scm", "--connect"])
        .env("ZAKO_ENDPOINT", "tcp://127.0.0.1:1");
    isolate(&mut command, "load-precheck");
    let output = run_command_with_timeout(&mut command, "load-precheck", EVAL_TIMEOUT);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "deep nested load succeeded:\n{stderr}"
    );
    assert!(
        stderr.contains("source nests 2000 levels deep"),
        "client-side prevalidation missed the spaced nested load:\n{stderr}"
    );
    assert!(
        !stderr.contains("no running daemon"),
        "--load connected before validating the client file:\n{stderr}"
    );
    let _ = fs::remove_dir_all(&fixture);
}

#[test]
fn transport_limits_bound_slow_frames_connections_and_inflight_bytes() {
    let daemon = TestDaemon::start_with_env(
        &root(),
        "transport-timeout",
        &[("ZAKO_TRANSPORT_READ_TIMEOUT_MS", "250".to_string())],
    );
    let probe = ClientEnvelope {
        session: SessionId(0),
        client: None,
        body: ClientMessage::Probe,
    };
    let mut idle = TcpStream::connect(daemon.address()).expect("connect idle");
    idle.set_read_timeout(Some(Duration::from_secs(3)))
        .expect("idle timeout");
    std::thread::sleep(Duration::from_millis(450));
    send_raw(&mut idle, &probe).expect("send probe");
    let reply: ServerEnvelope = read_frame(&mut idle).expect("idle pong");
    assert!(matches!(reply.body, ServerMessage::Pong { .. }));

    let mut slow = TcpStream::connect(daemon.address()).expect("connect slow");
    slow.write_all(&1024u32.to_le_bytes())
        .expect("write header");
    slow.set_read_timeout(Some(Duration::from_secs(3)))
        .expect("slow timeout");
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut buffer = [0u8; 1];
    let closed = loop {
        match slow.read(&mut buffer) {
            Ok(0) => break true,
            Ok(_) => break false,
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::ConnectionReset
                        | std::io::ErrorKind::ConnectionAborted
                        | std::io::ErrorKind::BrokenPipe
                ) =>
            {
                break true;
            }
            Err(error)
                if matches!(
                    error.kind(),
                    std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                ) =>
            {
                if Instant::now() >= deadline {
                    break false;
                }
            }
            Err(_) => break true,
        }
    };
    assert!(closed, "partial frame was not closed by the read timeout");
    assert!(zako_protocol::probe_daemon(&daemon.endpoint).is_ok());

    let cap = TestDaemon::start_with_env(
        &root(),
        "transport-cap",
        &[("ZAKO_MAX_CONNECTIONS", "2".to_string())],
    );
    let mut first = TcpStream::connect(cap.address()).expect("connect first");
    first
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("first timeout");
    send_raw(&mut first, &probe).expect("first probe");
    let reply: ServerEnvelope = read_frame(&mut first).expect("first pong");
    assert!(matches!(reply.body, ServerMessage::Pong { .. }));
    let mut second = TcpStream::connect(cap.address()).expect("connect second");
    second
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("second timeout");
    send_raw(&mut second, &probe).expect("second probe");
    let reply: ServerEnvelope = read_frame(&mut second).expect("second pong");
    assert!(matches!(reply.body, ServerMessage::Pong { .. }));

    let mut third = TcpStream::connect(cap.address()).expect("connect third");
    third
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("third timeout");
    let mut byte = [0u8; 1];
    assert!(
        matches!(third.read(&mut byte), Ok(0) | Err(_)),
        "connection over the cap was kept open"
    );
    send_raw(&mut first, &probe).expect("first probe after cap");
    let reply: ServerEnvelope = read_frame(&mut first).expect("existing pong");
    assert!(matches!(reply.body, ServerMessage::Pong { .. }));

    let budget = TestDaemon::start_with_env(
        &root(),
        "transport-budget",
        &[("ZAKO_MAX_INFLIGHT_BYTES", "1024".to_string())],
    );
    let mut oversized = TcpStream::connect(budget.address()).expect("connect oversized");
    oversized
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("oversized timeout");
    oversized
        .write_all(&2048u32.to_le_bytes())
        .expect("write oversized header");
    let mut byte = [0u8; 1];
    assert!(
        matches!(oversized.read(&mut byte), Ok(0) | Err(_)),
        "oversized frame over the in-flight budget was kept open"
    );
    let mut healthy = TcpStream::connect(budget.address()).expect("connect healthy");
    healthy
        .set_read_timeout(Some(Duration::from_secs(3)))
        .expect("healthy timeout");
    for _ in 0..2 {
        send_raw(&mut healthy, &probe).expect("healthy probe");
        let reply: ServerEnvelope = read_frame(&mut healthy).expect("healthy pong");
        assert!(matches!(reply.body, ServerMessage::Pong { .. }));
    }
}

#[test]
fn issue_39_nested_load_uses_the_client_file_directory() {
    let fixture = root()
        .join("target")
        .join(format!("issues-39-nested-{}", std::process::id()));
    let _ = fs::remove_dir_all(&fixture);
    let daemon_dir = fixture.join("daemon");
    let client_dir = fixture.join("client");
    fs::create_dir_all(&daemon_dir).expect("create daemon cwd");
    fs::create_dir_all(&client_dir).expect("create client cwd");
    let daemon_helper = daemon_dir.join("helper.scm");
    let client_helper = client_dir.join("helper.scm");
    fs::write(
        &daemon_helper,
        "(error \"loaded-helper-from-daemon-cwd\")\n",
    )
    .expect("write daemon");
    fs::write(
        &client_helper,
        "(error \"loaded-helper-from-client-cwd\")\n",
    )
    .expect("write client");
    fs::write(client_dir.join("main.scm"), "(load \"helper.scm\")\n").expect("write main");

    let daemon = TestDaemon::start(&daemon_dir, "39-nested");
    let run = |label: &str| {
        let mut command = zako();
        command
            .current_dir(&client_dir)
            .args(["--load", "main.scm", "--connect"])
            .env("ZAKO_ENDPOINT", &daemon.endpoint);
        isolate(&mut command, label);
        run_command_with_timeout(&mut command, label, EVAL_TIMEOUT)
    };
    let output = run("issue-39-nested-both");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("loaded-helper-from-client-cwd") && !stderr.contains("daemon-cwd"),
        "nested load did not use the client file directory:\n{stderr}"
    );

    fs::remove_file(&daemon_helper).expect("remove daemon helper");
    let output = run("issue-39-nested-client");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("loaded-helper-from-client-cwd"),
        "nested load missed the client helper:\n{stderr}"
    );

    fs::remove_file(&client_helper).expect("remove client helper");
    fs::write(
        &daemon_helper,
        "(error \"loaded-helper-from-daemon-cwd\")\n",
    )
    .expect("write daemon");
    let output = run("issue-39-nested-missing");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success(),
        "missing nested load unexpectedly succeeded"
    );
    assert!(
        !stderr.contains("loaded-helper-from-daemon-cwd"),
        "nested load switched to the daemon file:\n{stderr}"
    );
    let _ = fs::remove_dir_all(&fixture);
}

#[test]
fn private_names_do_not_leak_or_break_the_shared_scratch_fallback() {
    let daemon = TestDaemon::start_without_welcome(&root(), "shared-names");
    let a = connect(&daemon.endpoint, ClientRole::Cli);
    let b = connect(&daemon.endpoint, ClientRole::Cli);
    eval(
        &a,
        1,
        "(%set-buffer-name! (%current-buffer) \"hidden-name\")",
    );
    assert_eq!(eval(&b, 1, "(%buffer-find \"hidden-name\")"), "0");
    let shared = eval_usize(&b, 2, "(%buffer-create \"hidden-name\")");
    assert_eq!(
        eval(&b, 3, &format!("(%buffer-name {shared})")),
        "hidden-name"
    );
    eval(&b, 4, &format!("(%buffer-kill {shared})"));

    eval(&a, 2, "(%set-buffer-name! (%current-buffer) \"*scratch*\")");
    eval(&a, 3, "(%buffer-kill (%buffer-find \"*scratch*\"))");
    assert_eq!(
        eval(&a, 4, "(buffer-name (window-buffer (selected-window)))"),
        "*scratch*"
    );
    assert_eq!(
        eval(
            &a,
            5,
            "(if (find-buffer \"*scratch*\") \"found\" \"missing\")"
        ),
        "found"
    );
}
