;;; lsp-smoke.scm --- manual end-to-end check for the LSP client.
;;;
;;; Needs a server to talk to. Either the fake one:
;;;   ZAKO_LSP_HOME=target/lsp-home ZAKO_LSP_COMMAND=python \
;;;   ZAKO_LSP_ARGS=lisp/tests/fixtures/fake-lsp.py zako --batch lisp/tests/lsp-smoke.scm
;;; or the real one:
;;;   ZAKO_LSP_HOME=target/lsp-home zako --batch lisp/tests/lsp-smoke.scm
;;;
;;; Not part of `cargo test`: it spawns a process and depends on what the server
;;; decides to publish.

(define (seed-sample-file)
  (if (file-exists? "target/lsp-work/sample.scm")
      #t
      (let ((buffer (get-buffer-create "lsp-seed")))
        (set-buffer buffer)
        (insert "(define x 1)\n(display x)\n")
        (save-buffer-to-file "target/lsp-work/sample.scm")
        (kill-buffer-object buffer))))

(seed-sample-file)
(visit-file "target/lsp-work/sample.scm")
(set-auto-mode)
(displayln (list 'start (lsp-start)))
(%redisplay)

;; Wait for diagnostics; a valid file may legitimately have none, so this is
;; informational rather than an assertion.
(let loop ((round 0))
  (if (>= round 40)
      #f
      (begin
        (%sleep-ms 50)
        (%redisplay)
        (if (> (%buffer-diagnostics-count (current-buffer)) 0)
            #f
            (loop (+ round 1))))))

(displayln (list 'status (%lsp-status) 'diagnostics (%buffer-diagnostics-count (current-buffer))))

;; `(display x)`: point on the `x` reference.
(goto-char 22)
(lsp-goto-definition)
(displayln (list 'definition-point (point) 'message (current-message)))

(lsp-hover)
(displayln (list 'hover (current-message)))

(%lsp-stop)
