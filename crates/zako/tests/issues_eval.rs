//! Regression tests for evaluation/document issues (#21, #22, #44, #45, #46, #56).

#[path = "issues_support/mod.rs"]
mod issues_support;

use std::fs;
use std::time::Duration;

use issues_support::{root, run_command_with_timeout, run_script, script_command};

#[test]
fn issue_21_incomplete_eval_buffer_reports_eof() {
    run_script("lisp/tests/issues/21-incomplete-eval-buffer-reports-success.scm");
}

#[test]
fn issue_22_eval_uses_source_not_display() {
    run_script("lisp/tests/issues/22-eval-uses-source-not-display.scm");
}

#[test]
fn issue_45_doc_quit_survives_killed_return_buffer() {
    run_script("lisp/tests/issues/45-doc-quit-after-return-buffer-killed.scm");
}

#[test]
fn issue_46_electric_modes_reset_on_major_mode() {
    run_script("lisp/tests/issues/46-electric-modes-outlive-scm-mode.scm");
}

#[test]
fn issue_56_missing_manual_is_actionable() {
    let fixture = root().join("target/issues-fixtures/issue56-core-without-doc");
    let core = fixture.join("core");
    let _ = fs::remove_dir_all(&fixture);
    fs::create_dir_all(&core).expect("create core fixture");
    for entry in fs::read_dir(root().join("lisp/core")).expect("list lisp/core") {
        let path = entry.expect("read core entry").path();
        if path.is_file() {
            let name = path.file_name().expect("core file name");
            fs::copy(&path, core.join(name)).expect("copy core file");
        }
    }

    let mut command = script_command("lisp/tests/issues/56-missing-manual-actionable-error.scm");
    command.env("ZAKO_CORE_DIR", &core);
    let output = run_command_with_timeout(
        &mut command,
        "issue56-missing-manual",
        Duration::from_secs(60),
    );
    assert!(
        output.status.success(),
        "missing manual test failed:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn issue_44_kill_sexp_excludes_virtual_text() {
    run_script("lisp/tests/issues/44-kill-sexp-excludes-virtual-text.scm");
}
