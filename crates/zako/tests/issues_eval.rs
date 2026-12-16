//! Regression tests for evaluation/document/editing issues (#21, #22, #44, #45, #46, #56).

#[path = "issues_support/mod.rs"]
mod issues_support;

use std::fs;
use std::time::Duration;

use issues_support::{root, run_command_with_timeout, run_script, script_command};

fn copy_core_fixture(name: &str) -> std::path::PathBuf {
    let fixture = root().join("target/issues-fixtures").join(name);
    let core = fixture.join("core");
    let _ = fs::remove_dir_all(&fixture);
    fs::create_dir_all(&core).expect("create core fixture");
    for entry in fs::read_dir(root().join("lisp/core")).expect("list lisp/core") {
        let path = entry.expect("read core entry").path();
        if path.is_file() {
            let file_name = path.file_name().expect("core file name");
            fs::copy(&path, core.join(file_name)).expect("copy core file");
        }
    }
    fixture
}

fn run_with_core_fixture(fixture: &std::path::Path, script: &str, label: &str) {
    let mut command = script_command(script);
    command.env("ZAKO_CORE_DIR", fixture.join("core"));
    let output = run_command_with_timeout(&mut command, label, Duration::from_secs(60));
    assert!(
        output.status.success(),
        "{label} failed:\n{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn issue_21_incomplete_eval_buffer_reports_eof() {
    run_script("lisp/tests/issues/21-incomplete-eval-buffer-reports-success.scm");
}

#[test]
fn issue_21b_unfinished_block_comment_reports_eof() {
    run_script("lisp/tests/issues/21b-eval-unfinished-block-comment.scm");
}

#[test]
fn issue_21c_eval_last_sexp_keeps_reader_alive() {
    run_script("lisp/tests/issues/21c-eval-last-sexp-incomplete-reader.scm");
}

#[test]
fn issue_22_eval_uses_source_not_display() {
    run_script("lisp/tests/issues/22-eval-uses-source-not-display.scm");
}

#[test]
fn issue_22b_eval_replaced_source_ranges() {
    run_script("lisp/tests/issues/22b-eval-replaced-source.scm");
}

#[test]
fn issue_45_doc_quit_survives_killed_return_buffer() {
    run_script("lisp/tests/issues/45-doc-quit-after-return-buffer-killed.scm");
}

#[test]
fn issue_45b_doc_quit_reuses_scratch() {
    run_script("lisp/tests/issues/45b-doc-quit-reuses-scratch.scm");
}

#[test]
fn issue_46_electric_modes_reset_on_major_mode() {
    run_script("lisp/tests/issues/46-electric-modes-outlive-scm-mode.scm");
}

#[test]
fn issue_56_missing_manual_is_actionable() {
    let fixture = copy_core_fixture("issue56-core-without-doc");
    run_with_core_fixture(
        &fixture,
        "lisp/tests/issues/56-missing-manual-actionable-error.scm",
        "issue56-missing-manual",
    );
}

#[test]
fn issue_56b_missing_chapter_is_actionable() {
    let fixture = copy_core_fixture("issue56b-core-without-chapter");
    let doc = fixture.join("doc");
    fs::create_dir_all(&doc).expect("create doc fixture");
    fs::write(
        doc.join("index.scm"),
        "(index (chapter \"ghost\" \"Ghost\" \"ghost.md\" 1 (node \"ghost\" \"Ghost\" 1)))\n",
    )
    .expect("write index fixture");
    run_with_core_fixture(
        &fixture,
        "lisp/tests/issues/56b-missing-chapter-actionable.scm",
        "issue56b-missing-chapter",
    );
}

#[test]
fn issue_44_kill_sexp_excludes_virtual_text() {
    run_script("lisp/tests/issues/44-kill-sexp-excludes-virtual-text.scm");
}

#[test]
fn issue_44b_kill_sexp_removes_fold_hidden_source() {
    run_script("lisp/tests/issues/44b-kill-sexp-fold-removes-hidden.scm");
}

#[test]
fn kill_sexp_handles_span_boundaries() {
    run_script("lisp/tests/virtual/kill-sexp-spans.scm");
}

#[test]
fn delete_region_removes_pure_fold_source() {
    run_script("lisp/tests/virtual/delete-region-pure-fold.scm");
}

#[test]
fn eval_error_lines_skip_comments() {
    run_script("lisp/tests/scm-mode/eval-error-comment-lines.scm");
}

#[test]
fn eval_region_rejects_incomplete_text() {
    run_script("lisp/tests/scm-mode/eval-region-incomplete.scm");
}

#[test]
fn eval_datum_comment_with_block_text_is_complete() {
    run_script("lisp/tests/scm-mode/eval-datum-comment-block-text.scm");
}

#[test]
fn eval_last_sexp_unfinished_comment_reports_eof() {
    run_script("lisp/tests/scm-mode/eval-last-sexp-unfinished-comment.scm");
}

#[test]
fn malformed_index_is_actionable_and_keeps_reader_alive() {
    let fixture = copy_core_fixture("malformed-index");
    let doc = fixture.join("doc");
    fs::create_dir_all(&doc).expect("create doc fixture");
    fs::write(doc.join("index.scm"), "(index (chapter").expect("write malformed index");
    run_with_core_fixture(
        &fixture,
        "lisp/tests/issues/56c-malformed-manual-reader.scm",
        "malformed-index",
    );
}

#[test]
fn malformed_index_wrong_shape_is_actionable_and_keeps_reader_alive() {
    let fixture = copy_core_fixture("malformed-index-shape");
    let doc = fixture.join("doc");
    fs::create_dir_all(&doc).expect("create doc fixture");
    fs::write(doc.join("index.scm"), "42").expect("write wrong-shape index");
    run_with_core_fixture(
        &fixture,
        "lisp/tests/issues/56c-malformed-manual-reader.scm",
        "malformed-index-shape",
    );
}

#[test]
fn malformed_chapter_wrong_shape_is_actionable_and_keeps_reader_alive() {
    let fixture = copy_core_fixture("malformed-chapter-shape");
    let doc = fixture.join("doc");
    fs::create_dir_all(&doc).expect("create doc fixture");
    fs::write(
        doc.join("index.scm"),
        "(index (chapter \"ghost\" \"Ghost\" \"ghost.md\" 1 (node \"ghost\" \"Ghost\" 1)))\n",
    )
    .expect("write index fixture");
    fs::write(doc.join("ghost.scm"), "42").expect("write wrong-shape chapter");
    run_with_core_fixture(
        &fixture,
        "lisp/tests/issues/56c-malformed-manual-reader.scm",
        "malformed-chapter-shape",
    );
}

#[test]
fn malformed_index_injection_is_rejected_without_side_effects() {
    let fixture = copy_core_fixture("malformed-index-injection");
    let doc = fixture.join("doc");
    fs::create_dir_all(&doc).expect("create doc fixture");
    fs::write(
        doc.join("index.scm"),
        "(index (chapter \"manual\" \"Manual\" \"manual.md\" 1 (node \"manual\" \"Manual\" 1)))\n) (define doc-injected 42)\n(",
    )
    .expect("write injection index");
    run_with_core_fixture(
        &fixture,
        "lisp/tests/issues/56c-malformed-manual-reader.scm",
        "malformed-index-injection",
    );
}

#[test]
fn malformed_chapter_is_actionable_and_keeps_reader_alive() {
    let fixture = copy_core_fixture("malformed-chapter");
    let doc = fixture.join("doc");
    fs::create_dir_all(&doc).expect("create doc fixture");
    fs::write(
        doc.join("index.scm"),
        "(index (chapter \"ghost\" \"Ghost\" \"ghost.md\" 1 (node \"ghost\" \"Ghost\" 1)))\n",
    )
    .expect("write index fixture");
    fs::write(
        doc.join("ghost.scm"),
        "(chapter \"ghost\" \"Ghost\"\n  (node \"ghost\" \"Ghost\" 1",
    )
    .expect("write malformed chapter");
    run_with_core_fixture(
        &fixture,
        "lisp/tests/issues/56c-malformed-manual-reader.scm",
        "malformed-chapter",
    );
}
