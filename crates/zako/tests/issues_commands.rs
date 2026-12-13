//! Regression tests for command/read-only issues (#43, #61, #62, #63, #64, #69, #73).

#[path = "issues_support/mod.rs"]
mod issues_support;

use issues_support::run_script;

#[test]
fn issue_43_read_only_kill_yank_state() {
    run_script("lisp/tests/issues/43-read-only-kill-yank-state.scm");
}

#[test]
fn issue_61_invalid_regexp_backreference() {
    run_script("lisp/tests/issues/61-invalid-regexp-backreference.scm");
}

#[test]
fn issue_62_sharp_s_case_preservation() {
    run_script("lisp/tests/issues/62-sharp-s-case-preservation.scm");
}

#[test]
fn issue_63_zero_width_eof_isearch_repeat() {
    run_script("lisp/tests/issues/63-zero-width-eof-isearch-repeat.scm");
}

#[test]
fn issue_64_read_only_command_state() {
    run_script("lisp/tests/issues/64-read-only-command-state.scm");
}

#[test]
fn issue_73_failed_yank_keeps_mark_unset() {
    run_script("lisp/tests/issues/73-failed-yank-keeps-mark.scm");
}

#[test]
fn issue_69_release_key_ignored() {
    run_script("lisp/tests/issues/69-key-kind-ignored.scm");
}
