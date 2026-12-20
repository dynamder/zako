;;; Fake LSP server -> diagnostics face, definition, hover and
;;; stop. The Rust test provides the server via ZAKO_LSP_*.

(if (string=? (%getenv "ZAKO_LSP_COMMAND") "")
    #t
    (begin
      (define-language
        "lsp-test" "scheme" "scheme" '("scm") '() '()
        (list (vector "lsp-test" (%getenv "ZAKO_LSP_COMMAND")
                      '("lisp/tests/fixtures/fake-lsp.py") "scheme" #t 3000
                      "{\"steel\":{\"diagnostics\":true}}" "null")))
      (set-buffer (visit-file "target/lsp-work/sample.scm"))
      (%set-buffer-language! (current-buffer) "lsp-test")
      (lsp-start)
      (check-echo "running" "LSP: running")
      (lsp-capabilities)
      (check-echo "capabilities"
                  (string-append
                    "LSP: encoding=utf-16 save=yes hover=yes definition=yes"
                    " symbols=yes references=no folding=yes completion=no"
                    " rename=no formatting=no range-formatting=no code-actions=no"
                    " signature-help=no inlay-hints=no semantic-tokens=no"
                    " workspace-symbols=no document-links=no"))
      (check "lsp configuration" "{\"diagnostics\":true}"
             (lsp-configuration "steel"))
      (check "lsp dotted configuration" "true"
             (lsp-configuration "steel.diagnostics"))
      (check "lsp folding ranges" 1 (length (folds)))
      (check "lsp document symbols" 2 (length (symbols)))
      (goto-char 2)
      (mark-symbol)
      (check-point "lsp symbol point" 1 8)
      (check "lsp symbol mark" 1 (mark))

      (let loop ((n 0))
        (if (and (< n 40) (= (%buffer-diagnostics-count (current-buffer)) 0))
            (begin (%sleep-ms 50) (%redisplay) (loop (+ n 1)))
            #t))
      (let loop ((n 0))
        (if (and (< n 40)
                 (not (string=? (buffer-text (current-buffer))
                                "(define y 2)\n(display x)\n")))
            (begin (%sleep-ms 50) (%redisplay) (loop (+ n 1)))
            #t))
      (check-buffer "lsp workspace edit" "(define y 2)\n(display x)\n")
      (check "lsp workspace edit dirty" #t (buffer-modified? (current-buffer)))
      (message (number->string (%buffer-diagnostics-count (current-buffer))))
      (check-echo "diagnostics" "3")
      (check-face "error face" 1 1 "error")
      (check-face "warning face" 2 2 "warning")
      (check-face "info face" 2 10 "info")

      (let ((source (current-buffer)))
        (let ((entries (diagnostics-list)))
          (check "lsp diagnostics listed" 3 (length entries))
          (check-echo "lsp diagnostics echo" "Diagnostics: 3")
          (check "lsp diagnostics first line"
                 "sample.scm:1:1: error: fake error [lsp-test]"
                 (%buffer-line-text (current-buffer) 0))
          (check "lsp diagnostics warning line"
                 "sample.scm:2:2: warning: fake warning [lsp-test]"
                 (%buffer-line-text (current-buffer) 1))
          (diagnostics-goto)
          (check "lsp diagnostic goto buffer" #t (eq? source (current-buffer)))
          (check-point "lsp diagnostic goto point" 1 1)
          (check-echo "lsp diagnostic goto echo" "Diagnostic: error: fake error")
          (next-error)
          (check-point "lsp next error point" 2 2)
          (check-echo "lsp next error echo" "Diagnostic: warning: fake warning")
          (next-error)
          (check-point "lsp next error info" 2 10)
          (check-echo "lsp next error info echo" "Diagnostic: info: fake info")
          (previous-error)
          (check-point "lsp previous error point" 2 2)
          (previous-error)
          (check-point "lsp previous error wraps" 1 1)))

      (let* ((source (current-buffer)))
        (goto-char (point-max))
        (insert "(")
        (let ((entries (diagnostics-list)))
          (check "merged lsp and syntax diagnostics" 4 (length entries))
          (check "merged diagnostics last line"
                 "sample.scm:3:1: error: syntax error [tree-sitter]"
                 (%buffer-line-text (current-buffer) 3)))
        (set-buffer source))

      (goto-char 22)
      (lsp-goto-definition)
      (check-point "definition point" 2 3)
      (check-echo "definition echo" "Definition")
      (check "no pending task after definition"
             "0"
             (number->string (vector-length (%task-list))))

      (lsp-hover)
      (check-echo "hover echo" "fake hover")
      (check "no pending task after hover"
             "0"
             (number->string (vector-length (%task-list))))

      (lsp-stop)
      (check-echo "stopped" "LSP: off")
      (check "diagnostics cleared"
             "0"
             (number->string (%buffer-diagnostics-count (current-buffer))))))
