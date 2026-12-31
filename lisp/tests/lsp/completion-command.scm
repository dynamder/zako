;;; lsp-completion drives the background completion task end to end and applies
;;; the single candidate returned by the fake server.

(test-start "completion-command")
(define dir (test-dir "lsp-completion-command"))
(define file (string-append dir "sample.scm"))
(test-write file "(define y 2)\n(display x)\n")
(define-language
  "lsp-completion-command" "scheme" "scheme" '("scm") '() '()
  (list (vector "lsp-completion-command" (test-python)
                '("lisp/tests/fixtures/fake-lsp.py" "--single-completion")
                "scheme" #f 3000 "null" "null")))
(set-buffer (visit-file file))
(%set-buffer-language! (current-buffer) "lsp-completion-command")
(lsp-start)
(goto-char 23)
(define applied (lsp-completion))
(check "completion command applied" #t applied)
(check-echo "completion command echo" "Inserted display")
(check-buffer "completion command buffer" "(define y 2)\n(display display)\n")
(check "completion command task drained" "0"
       (number->string (vector-length (%task-list))))
(%buffer-undo! (current-buffer))
(check-buffer "completion command undo" "(define y 2)\n(display x)\n")
(lsp-stop)
