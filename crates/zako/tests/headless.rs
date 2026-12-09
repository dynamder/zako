//! End-to-end headless tests: load the Scheme core and replay key scripts.

use std::path::PathBuf;
use std::process::Command;

fn root() -> PathBuf {
    std::env::current_dir()
        .expect("cwd")
        .ancestors()
        .find(|dir| dir.join("lisp").join("core").join("init.scm").is_file())
        .expect("workspace root with lisp/core")
        .to_path_buf()
}

fn zako() -> Command {
    let mut command = Command::new(zako_binary());
    command.current_dir(root());
    command
}

fn zako_binary() -> PathBuf {
    let name = format!("zako{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .expect("current exe")
        .ancestors()
        .map(|dir| dir.join(&name))
        .find(|candidate| candidate.is_file())
        .expect("zako binary next to the test artifacts")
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
fn new_scm_buffer_uses_scm_mode() {
    let output = zako()
        .args(["--keys", "lisp/tests/keys/new-buffer.zkeys", "--dump-frame"])
        .output()
        .expect("run new-buffer keys");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("new-file.scm"), "frame: {text}");
    assert!(text.contains("Scheme"), "frame: {text}");
}

#[test]
fn write_file_to_scm_sets_scm_mode() {
    let path = root().join("target/headless-new-buffer.scm");
    let _ = std::fs::remove_file(&path);

    let output = zako()
        .args(["--keys", "lisp/tests/keys/write-scm.zkeys", "--dump-frame"])
        .output()
        .expect("run write-scm keys");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("headless-new-buffer.scm"), "frame: {text}");
    assert!(text.contains("Scheme"), "frame: {text}");
    let _ = std::fs::remove_file(&path);
}

#[test]
fn scm_indent_key_script() {
    let output = zako()
        .args([
            "--keys",
            "lisp/tests/keys/scm-indent.zkeys",
            "--dump-buffer",
            "lisp/tests/scm/indent-input.scm",
        ])
        .output()
        .expect("run scm indent keys");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        text.trim_end_matches('\n'),
        "(define (foo x)\n  (+ x 1))",
        "scm indent output: {text:?}"
    );
}

#[test]
fn typing_and_undo_key_scripts() {
    let typing = zako()
        .args(["--keys", "lisp/tests/keys/typing.zkeys", "--dump-buffer"])
        .output()
        .expect("run typing keys");
    assert!(
        typing.status.success(),
        "{}",
        String::from_utf8_lossy(&typing.stderr)
    );
    let text = String::from_utf8_lossy(&typing.stdout);
    assert_eq!(text.trim_end(), "ello 你好!", "typing output: {text:?}");

    let undo = zako()
        .args(["--keys", "lisp/tests/keys/undo.zkeys", "--dump-buffer"])
        .output()
        .expect("run undo keys");
    assert!(
        undo.status.success(),
        "{}",
        String::from_utf8_lossy(&undo.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&undo.stdout).trim_end(), "");
}

#[test]
fn minibuffer_cancel_and_mx() {
    let cancel = zako()
        .args(["--keys", "lisp/tests/keys/cancel.zkeys", "--dump-buffer"])
        .output()
        .expect("run cancel keys");
    assert!(cancel.status.success());
    assert_eq!(String::from_utf8_lossy(&cancel.stdout).trim_end(), "after");

    let mx = zako()
        .args(["--keys", "lisp/tests/keys/mx.zkeys", "--dump-buffer"])
        .output()
        .expect("run mx keys");
    assert!(mx.status.success());
    assert_eq!(String::from_utf8_lossy(&mx.stdout).trim_end(), "Z");
}

#[test]
fn kill_yank_and_prefix_cancel() {
    let kill_yank = zako()
        .args(["--keys", "lisp/tests/keys/kill-yank.zkeys", "--dump-buffer"])
        .output()
        .expect("run kill-yank keys");
    assert!(kill_yank.status.success());
    assert_eq!(
        String::from_utf8_lossy(&kill_yank.stdout).trim_end(),
        "hello"
    );

    let cancel = zako()
        .args([
            "--keys",
            "lisp/tests/keys/prefix-cancel.zkeys",
            "--dump-buffer",
        ])
        .output()
        .expect("run prefix-cancel keys");
    assert!(cancel.status.success());
    assert_eq!(String::from_utf8_lossy(&cancel.stdout).trim_end(), "ok");
}

#[test]
fn session_scripts_pass() {
    let dir = root().join("lisp/tests/sessions");
    let mut scripts: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("sessions dir")
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            (path.extension()? == "zkeys").then_some(path)
        })
        .collect();
    scripts.sort();
    assert!(
        !scripts.is_empty(),
        "no session scripts in {}",
        dir.display()
    );

    for script in scripts {
        let output = zako()
            .arg("--keys")
            .arg(&script)
            .output()
            .expect("run session script");
        assert!(
            output.status.success(),
            "{} failed:\n{}{}",
            script.display(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn eval_failure_reports_the_script_line() {
    let script = root().join("target/headless-eval-fail.zkeys");
    std::fs::write(&script, "eval: \"(car 1)\"\n").expect("write script");
    let output = zako()
        .arg("--keys")
        .arg(&script)
        .output()
        .expect("run eval failure");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(":1: eval:"), "stderr: {stderr}");
    assert!(stderr.contains("car expected"), "stderr: {stderr}");
}

#[test]
fn check_failure_writes_an_artifact() {
    let script = root().join("target/headless-check-fail.zkeys");
    let artifacts = root().join("target/zako-sessions/headless-check-fail");
    let _ = std::fs::remove_dir_all(&artifacts);
    std::fs::write(&script, "expect-line: 1 \"nope\"\n").expect("write script");
    let output = zako()
        .arg("--keys")
        .arg(&script)
        .output()
        .expect("run check failure");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("line 1"), "stderr: {stderr}");
    assert!(
        artifacts.join("actual.txt").is_file(),
        "missing artifact in {}",
        artifacts.display()
    );
}

#[test]
fn snapshot_bless_then_compare() {
    let id = std::process::id();
    let dir = root()
        .join("target")
        .join(format!("headless-snapshot-{id}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create snapshot dir");
    let script = dir.join(format!("snapshot-{id}.zkeys"));
    std::fs::write(&script, "size: 40x10\nsnapshot: first\n").expect("write script");
    let baselines = dir.join("baselines");
    let file = baselines.join(format!("snapshot-{id}.first.frame"));

    let bless = zako()
        .arg("--keys")
        .arg(&script)
        .arg("--bless")
        .arg("--snapshots")
        .arg(&baselines)
        .output()
        .expect("bless");
    assert!(
        bless.status.success(),
        "{}",
        String::from_utf8_lossy(&bless.stderr)
    );
    assert!(file.is_file(), "missing baseline {}", file.display());

    let pass = zako()
        .arg("--keys")
        .arg(&script)
        .arg("--snapshots")
        .arg(&baselines)
        .output()
        .expect("compare");
    assert!(
        pass.status.success(),
        "{}",
        String::from_utf8_lossy(&pass.stderr)
    );

    std::fs::write(&file, "# changed\n").expect("corrupt baseline");
    let fail = zako()
        .arg("--keys")
        .arg(&script)
        .arg("--snapshots")
        .arg(&baselines)
        .output()
        .expect("compare mismatch");
    assert!(!fail.status.success());
    let stderr = String::from_utf8_lossy(&fail.stderr);
    assert!(stderr.contains("snapshot"), "stderr: {stderr}");

    let _ = std::fs::remove_dir_all(&dir);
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
        .args(["--keys", "lisp/tests/lsp/missing-server.zkeys"])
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
        .args(["--keys", "lisp/tests/lsp/lsp-session.zkeys"])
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
        .args(["--keys", "lisp/tests/big/big.zkeys"])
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
        .args(["--keys", "lisp/tests/core/custom-core.zkeys"])
        .output()
        .expect("run custom core");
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

    let script = root().join("lisp/tests/sessions/a1-first-frame.zkeys");
    let output = Command::new(&binary)
        .current_dir(&dir)
        .env_remove("ZAKO_CORE_DIR")
        .arg("--keys")
        .arg(&script)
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
fn quit_prompt_can_save_a_modified_file() {
    let id = std::process::id();
    let file = format!("target/quit-save-{id}.txt");
    let script = root().join(format!("target/quit-save-{id}.zkeys"));
    let _ = std::fs::remove_file(root().join(&file));
    std::fs::write(
        &script,
        format!(
            "size: 80x24\nopen: {file}\neval: \"(delete-region 0 (point-max))\"\ntext: saved\nC-x C-c\nexpect-minibuffer: \"Save modified buffers? (y/n) \"\ntext: y\nEnter\n"
        ),
    )
    .expect("write quit script");
    let output = zako()
        .arg("--keys")
        .arg(&script)
        .output()
        .expect("run quit-save session");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        std::fs::read(root().join(&file)).expect("saved file"),
        b"saved"
    );
    let _ = std::fs::remove_file(root().join(&file));
    let _ = std::fs::remove_file(&script);
}

#[test]
fn init_file_is_loaded_in_headless_mode() {
    let id = std::process::id();
    let init = root().join(format!("target/init-loaded-{id}.scm"));
    std::fs::write(&init, "(message \"init loaded\")\n").expect("write init");
    let output = zako()
        .args(["--keys", "lisp/tests/init/init-loaded.zkeys", "--init"])
        .arg(&init)
        .output()
        .expect("run init-loaded session");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let _ = std::fs::remove_file(&init);
}

#[test]
fn init_errors_are_visible_and_do_not_stop_startup() {
    let id = std::process::id();
    let init = root().join(format!("target/init-error-{id}.scm"));
    std::fs::write(&init, "(error \"boom\")\n").expect("write init");
    let output = zako()
        .args(["--keys", "lisp/tests/init/init-error.zkeys", "--init"])
        .arg(&init)
        .output()
        .expect("run init-error session");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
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
    let script = root().join("lisp/tests/sessions/typing.zkeys");
    let output = Command::new(&binary)
        .current_dir(&dir)
        .env("ZAKO_CORE_DIR", dir.join("no-such-core"))
        .arg("--keys")
        .arg(&script)
        .output()
        .expect("run copied binary");
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("missing core entry point") || stderr.contains("cannot find lisp/core"),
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
        stderr.contains("not a terminal; use --cli, --batch or --keys"),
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

fn run_encoding_script(script: &str, file: &str, input: &[u8]) -> Vec<u8> {
    let path = root().join(file);
    std::fs::write(&path, input).expect("write fixture");
    let output = zako()
        .arg("--keys")
        .arg(root().join("lisp/tests/encoding").join(script))
        .output()
        .expect("run encoding script");
    assert!(
        output.status.success(),
        "{script} failed:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let bytes = std::fs::read(&path).expect("read saved file");
    let _ = std::fs::remove_file(&path);
    bytes
}

#[test]
fn crlf_roundtrip_keeps_line_endings() {
    let bytes = run_encoding_script("crlf.zkeys", "target/encoding-crlf.txt", b"one\r\ntwo\r\n");
    assert_eq!(bytes, b"one!\r\ntwo\r\n");
}

#[test]
fn gbk_roundtrip_keeps_encoding() {
    let bytes = run_encoding_script(
        "gbk.zkeys",
        "target/encoding-gbk.txt",
        &[0xD6, 0xD0, 0xCE, 0xC4, b'\n'],
    );
    assert_eq!(bytes, &[0xD6, 0xD0, 0xCE, 0xC4, b'!', b'\n']);
}

#[test]
fn utf16le_bom_roundtrip_keeps_encoding() {
    let bytes = run_encoding_script(
        "utf16.zkeys",
        "target/encoding-utf16.txt",
        &[0xFF, 0xFE, 0x2D, 0x4E, 0x87, 0x65, 0x0A, 0x00],
    );
    assert_eq!(
        bytes,
        &[0xFF, 0xFE, 0x2D, 0x4E, 0x87, 0x65, 0x21, 0x00, 0x0A, 0x00]
    );
}

#[test]
fn ansi_dump_emits_sgr() {
    let output = zako()
        .args([
            "--keys",
            "lisp/tests/sessions/ui-faces.zkeys",
            "--dump-frame=ansi",
        ])
        .output()
        .expect("run ansi dump");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("\u{1b}["), "no SGR in output: {text:?}");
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
fn one_shot_query_reports_state_and_size() {
    let output = zako()
        .args(["--query", "state", "--json"])
        .output()
        .expect("run --query state");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let state: serde_json::Value = serde_json::from_slice(&output.stdout).expect("state is JSON");
    assert!(state.get("buffers").is_some(), "no buffers: {state}");
    assert!(state.get("version").is_some(), "no version: {state}");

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
    use std::net::TcpListener;
    use std::process::Stdio;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use zako_protocol::{
        Client, ClientMessage, ClientRole, QueryResult, RemoteClient, ServerMessage,
    };

    fn free_port() -> u16 {
        TcpListener::bind("127.0.0.1:0")
            .expect("bind ephemeral")
            .local_addr()
            .expect("local addr")
            .port()
    }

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

    let port = free_port();
    let endpoint = format!("tcp://127.0.0.1:{port}");
    let mut child = Command::new(zako_binary())
        .arg("--daemon")
        .env("ZAKO_ENDPOINT", &endpoint)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn daemon");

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

    child.kill().expect("stop daemon");
    let _ = child.wait();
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
    for script in scripts {
        let output = zako()
            .args([
                "--load",
                "lisp/tests/collab/harness.scm",
                "--load",
                script.to_str().expect("utf8 script"),
            ])
            .output()
            .expect("run collab script");
        assert!(
            output.status.success(),
            "{} failed:\n{}{}",
            script.display(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
