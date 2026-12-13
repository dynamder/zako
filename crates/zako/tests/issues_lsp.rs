//! Regression tests for open LSP host issues.

#[path = "issues_support/mod.rs"]
mod issues_support;

use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use issues_support::{run_command_with_timeout, run_script, script_command, test_python};

static SERIAL: Mutex<()> = Mutex::new(());

fn serial() -> MutexGuard<'static, ()> {
    SERIAL.lock().unwrap_or_else(|poison| poison.into_inner())
}

fn require_python() {
    assert!(
        test_python().is_some(),
        "python3 is required to run the LSP issue repros"
    );
}

#[test]
fn issue_31_many_uri_apply_edit_stays_linear() {
    let _serial = serial();
    require_python();
    run_script("lisp/tests/issues/31-many-uri-workspace-edit.scm");
}

#[test]
fn issue_32_definition_outside_the_workspace_is_not_opened() {
    let _serial = serial();
    require_python();
    run_script("lisp/tests/issues/32-definition-outside-workspace.scm");
}

#[test]
fn issue_33_stop_does_not_block_on_a_stalled_stdin() {
    let _serial = serial();
    require_python();
    let mut command = script_command("lisp/tests/issues/33-stop-with-blocked-stdin.scm");
    let output = run_command_with_timeout(
        &mut command,
        "issue #33: lsp-stop with a blocked stdin write",
        Duration::from_secs(15),
    );
    assert!(
        output.status.success(),
        "issue #33: lsp-stop blocked on the stalled stdin write; the script printed \
         BEFORE-STOP but never reached POSTSTOP (expected under 5s):\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn issue_51_failed_apply_edit_is_atomic() {
    let _serial = serial();
    require_python();
    run_script("lisp/tests/issues/51-failed-apply-edit-is-atomic.scm");
}

#[test]
fn issue_68_nul_uri_does_not_create_a_phantom_buffer() {
    let _serial = serial();
    require_python();
    run_script("lisp/tests/issues/68-nul-uri-does-not-create-buffer.scm");
}
