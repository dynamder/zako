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
