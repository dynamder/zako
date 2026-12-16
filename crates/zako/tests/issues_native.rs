//! Regression tests for native id/buffer issues (#41, #55, #58, #59, #60).

#[path = "issues_support/mod.rs"]
mod issues_support;

use issues_support::run_script;

#[test]
fn issue_41_cyclic_value_stringifies() {
    run_script("lisp/tests/issues/41-value-to-string-cyclic-box.scm");
}

#[test]
fn issue_55_primitive_ids_are_validated() {
    run_script("lisp/tests/issues/55-primitive-ids-validated.scm");
}

#[test]
fn issue_58_missing_ids_error_consistently() {
    run_script("lisp/tests/issues/58-missing-ids-error-consistently.scm");
}

#[test]
fn issue_59_buffer_names_stay_unique() {
    run_script("lisp/tests/issues/59-buffer-names-stay-unique.scm");
}

#[test]
fn issue_60_unknown_task_errors() {
    run_script("lisp/tests/issues/60-unknown-task-errors.scm");
}
