;;; harness.scm --- helpers for the known-bug suite.
;;;
;;; Every script in this directory asserts the CORRECT behavior for one
;;; documented bug (see docs/testing.md). While the bug is unfixed, the script
;;; fails, panics, or times out; the runner in crates/zako/tests/bugs.rs counts
;;; that as expected. Once a script passes, move it to lisp/tests/collab/ and
;;; delete its row from the runner's expectations.
;;;
;;; Loaded after lisp/tests/collab/harness.scm.

(define (bug-start id)
  (display (string-append "BUG " id " START\n")))

(define (bug-dir name)
  (let ((path (string-append "target/bugs/" name "/")))
    (%make-directory path)
    path))

(define (bug-write path text)
  (let ((previous (current-buffer))
        (buffer (get-buffer-create " *bug-write*")))
    (set-buffer buffer)
    (delete-region 0 (point-max))
    (insert text)
    (%buffer-save-as! buffer (expand-file-name path))
    (set-buffer previous)
    #t))

(define (bug-python)
  (let ((value (%getenv "BUG_PYTHON")))
    (if (string=? value "") "python" value)))

(define (bug-outside-path) (%getenv "BUG_SECRET_PATH"))

(define (bug-outside-text) (%getenv "BUG_SECRET_TEXT"))

(define (bug-lsp-spec id mode log args)
  (define-language id "scheme" "scheme" (list "txt") '() '()
    (list (vector id
                  (bug-python)
                  (append (list "lisp/tests/bugs/lsp-server.py" mode log) args)
                  "scheme" #t 1500 "null" "null"))))

;; Start a session and return its status string (never raises).
(define (bug-lsp-start id mode log args)
  (bug-lsp-spec id mode log args)
  (with-handler (lambda (error) (string-append "ERR " (value->string error)))
                (%lsp-start (current-buffer))))

;; Let the event loop run for at most `ms` milliseconds.
(define (bug-wait ms)
  (let loop ((left ms))
    (if (> left 0)
        (begin (%sleep-ms 20) (%redisplay) (loop (- left 20)))
        #t)))

(define (bug-log-text path)
  (if (file-exists? path) (file-text path) ""))

(define (bug-count-buffers-with-suffix suffix)
  (let loop ((buffers (buffer-list)) (count 0))
    (if (null? buffers)
        count
        (let ((file (%buffer-file-name (car buffers))))
          (loop (cdr buffers)
                (if (string-suffix? suffix file) (+ count 1) count))))))

(provide bug-start bug-dir bug-write bug-python bug-outside-path bug-outside-text
         bug-lsp-spec bug-lsp-start bug-wait bug-log-text bug-count-buffers-visiting)
