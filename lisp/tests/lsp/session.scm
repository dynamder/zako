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
                    " symbols=yes references=yes folding=yes completion=yes"
                    " rename=yes formatting=yes range-formatting=yes code-actions=no"
                    " signature-help=no inlay-hints=no semantic-tokens=no"
                    " workspace-symbols=no document-links=no"))
      (check "lsp configuration" "{\"diagnostics\":true}"
             (lsp-configuration "steel"))
      (check "lsp dotted configuration" "true"
             (lsp-configuration "steel.diagnostics"))
      (check "lsp folding ranges" 1 (length (folds)))
      (let ((rows (symbols)))
        (check "lsp document symbols" 3 (length rows))
        (check "lsp symbol row shape" 8 (vector-length (car rows)))
        (check "lsp symbol root depth/parent" (list 0 -1)
               (list (vector-ref (car rows) 6) (vector-ref (car rows) 7)))
        (check "lsp symbol child depth/parent" (list 1 0)
               (list (vector-ref (list-ref rows 1) 6)
                     (vector-ref (list-ref rows 1) 7)))
        (check "lsp symbol grandchild depth/parent" (list 2 1)
               (list (vector-ref (list-ref rows 2) 6)
                     (vector-ref (list-ref rows 2) 7))))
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

      (set-buffer-text! (current-buffer) "(define y 2)\n(display x)\n")
      (goto-char 23)
      (let* ((rows (%lsp-completion (current-buffer) (point)))
             (first (vector-ref rows 0))
             (second (vector-ref rows 1)))
        (check "completion count" 2 (vector-length rows))
        (check "completion label" "display" (vector-ref first 0))
        (check "completion kind" "function" (vector-ref first 1))
        (check "completion detail" "procedure" (vector-ref first 2))
        (check "completion documentation" "Show a value" (vector-ref first 3))
        (check "completion insert" "display" (vector-ref first 4))
        (check "completion range" (list 22 23)
               (list (vector-ref first 5) (vector-ref first 6)))
        (check "completion fallback prefix range" (list 22 23)
               (list (vector-ref second 5) (vector-ref second 6))))
      (let ((result (%task-await (%task-spawn-lsp "completion" (current-buffer) 23))))
        (check "completion task status" "ok" (vector-ref result 1))
        (check "completion task rows" 2 (vector-length (vector-ref result 2))))
      (check "no pending task after completion"
             "0"
             (number->string (vector-length (%task-list))))
      (let ((rows (lsp-completion-candidates)))
        (check "completion candidates" 2 (length rows))
        (lsp-completion-apply (car rows)))
      (check-buffer "lsp completion applied" "(define y 2)\n(display display)\n")
      (%buffer-undo! (current-buffer))
      (check-buffer "lsp completion undone" "(define y 2)\n(display x)\n")

      (goto-char 23)
      (let* ((rows (%lsp-references (current-buffer) (point)))
             (first (vector-ref rows 0)))
        (check "references count" 2 (vector-length rows))
        (check "reference path" #t (string-suffix? "sample.scm" (vector-ref first 0)))
        (check "reference range" (list 8 9)
               (list (vector-ref first 1) (vector-ref first 2))))
      (let ((result (%task-await (%task-spawn-lsp "references" (current-buffer) 23))))
        (check "references task status" "ok" (vector-ref result 1))
        (check "references task rows" 2 (vector-length (vector-ref result 2))))
      (let ((source (current-buffer)))
        (lsp-references)
        (check-echo "references echo" "References: 2")
        (check "references buffer" "*References*" (buffer-name (current-buffer)))
        (check "reference line" #t
               (string-suffix? ":8-9" (%buffer-line-text (current-buffer) 0)))
        (lsp-references-goto)
        (check "references goto buffer" #t (eq? source (current-buffer)))
        (check-point "references goto point" 1 9))

      (goto-char 23)
      (let ((prepared (%lsp-prepare-rename (current-buffer) (point))))
        (check "prepare rename range" (list 22 23)
               (list (vector-ref prepared 0) (vector-ref prepared 1)))
        (check "prepare rename placeholder" "x" (vector-ref prepared 2)))
      (goto-char 23)
      (lsp-rename "value")
      (check-buffer "lsp rename" "(define value 2)\n(display value)\n")
      (check-echo "lsp rename echo" "Renamed: 2 edit(s) in 1 file(s)")
      (%buffer-undo! (current-buffer))
      (check-buffer "lsp rename undone" "(define y 2)\n(display x)\n")

      (let ((rows (%lsp-format (current-buffer))))
        (check "format rows" 1 (vector-length rows))
        (check "format row" (list 0 12 "(define x 1)")
               (list (vector-ref (vector-ref rows 0) 0)
                     (vector-ref (vector-ref rows 0) 1)
                     (vector-ref (vector-ref rows 0) 2))))
      (lsp-format)
      (check-echo "lsp format echo" "Formatted: 1 edit(s)")
      (check-buffer "lsp format" "(define x 1)\n(display x)\n")
      (set-buffer-text! (current-buffer) "(define x 1)\n(display x)\n")
      (goto-char 0)
      (let ((rows (%lsp-format-range (current-buffer) 0 12)))
        (check "format range rows" 1 (vector-length rows))
        (check "format range row" (list 0 12 "formatted")
               (list (vector-ref (vector-ref rows 0) 0)
                     (vector-ref (vector-ref rows 0) 1)
                     (vector-ref (vector-ref rows 0) 2))))
      (lsp-format-range 0 12)
      (check-echo "lsp range format echo" "Formatted: 1 edit(s)")
      (check-buffer "lsp range format" "formatted\n(display x)\n")

      (lsp-stop)
      (check-echo "stopped" "LSP: off")
      (check "diagnostics cleared"
             "0"
             (number->string (%buffer-diagnostics-count (current-buffer))))))
