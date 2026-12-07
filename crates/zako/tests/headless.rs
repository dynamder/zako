//! End-to-end headless tests: load the Scheme core and replay key scripts.

use std::path::PathBuf;
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
}

fn zako() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_zako"));
    command.current_dir(root());
    command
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
