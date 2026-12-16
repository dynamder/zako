//! Regression tests for core editing issues (#17, #19, #20, #34, #42, #47).

#[path = "issues_support/mod.rs"]
mod issues_support;

use issues_support::run_script;

#[test]
fn issue_17_regression() {
    run_script("lisp/tests/issues/17-boundary-insert-keeps-source.scm");
}

#[test]
fn issue_19_regression() {
    run_script("lisp/tests/issues/19-multi-edit-undo-group.scm");
}

#[test]
fn issue_20_regression() {
    run_script("lisp/tests/issues/20-failed-undo-replays-on-redo.scm");
}

#[test]
fn issue_34_regression() {
    run_script("lisp/tests/issues/34-zero-width-replace-undo-source.scm");
}

#[test]
fn issue_42_regression() {
    run_script("lisp/tests/issues/42-buffer-set-text-respects-read-only.scm");
}

#[test]
fn issue_47_regression() {
    run_script("lisp/tests/issues/47-insert-span-anchor-after-redo.scm");
}
