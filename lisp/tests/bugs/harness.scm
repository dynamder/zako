;;; harness.scm --- known-bug suite helpers.
;;;
;;; Every script in this directory asserts the CORRECT behavior for one defect
;;; (see docs/testing.md). While the defect is unfixed the script fails, panics,
;;; or times out; the runner in crates/zako/tests/bugs.rs treats that as
;;; expected. Once a script passes, move it into the matching
;;; lisp/tests/integration/<feature>/ directory.
;;;
;;; Loaded after lisp/tests/integration/harness.scm; use its test-* helpers for
;;; assertions and LSP control. Scripts cannot use quoted pairs because the
;;; whole suite runs through --load: write alists as (list (cons ...)).

(define (bug-start id)
  (display (string-append "BUG " id " START\n")))

(define (bug-dir name)
  (let ((path (string-append "target/bugs/" name "/")))
    (%make-directory path)
    path))

(provide bug-start bug-dir)
