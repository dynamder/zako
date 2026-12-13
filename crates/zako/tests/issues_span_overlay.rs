//! Regression test for virtual span creation cost (#52).

#[path = "issues_support/mod.rs"]
mod issues_support;

use issues_support::run_script;

#[test]
fn issue_52_span_creation_is_linear() {
    run_script("lisp/tests/issues/52-span-creation-quadratic.scm");
}
