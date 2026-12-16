//! Regression tests for virtual span and overlay costs (#52, #53).

#[path = "issues_support/mod.rs"]
mod issues_support;

use issues_support::run_script;

#[test]
fn issue_52_span_creation_is_linear() {
    run_script("lisp/tests/issues/52-span-creation-quadratic.scm");
}

#[test]
fn issue_52_replace_span_creation_is_linear() {
    run_script("lisp/tests/issues/52-span-replace-quadratic.scm");
}

#[test]
fn issue_52_non_append_span_creation_is_near_linear() {
    run_script("lisp/tests/issues/52-span-creation-non-append.scm");
}
