;;; scm-test.scm --- regression tests for scm-mode editing primitives.

(define *checks* 0)

(define (check name expected actual)
  (set! *checks* (+ *checks* 1))
  (if (equal? expected actual)
      #t
      (error (string-append name
                            ": expected " (value->string expected)
                            ", got " (value->string actual)))))

(define (reset-buffer! text)
  (set-buffer (find-buffer "*scratch*"))
  (delete-region 0 (point-max))
  (insert text)
  (goto-char 0)
  (current-buffer))

(define (line-start line)
  (car (line-bounds line)))

;; --- scm-mode wiring -----------------------------------------------------

(check "scratch starts in scm-mode" 'scm-mode (major-mode))
(check "C-j is local indent" 'newline-and-indent (lookup-key-exact "C-j"))
(check "scheme mode name" "Scheme" (mode-name))
(check "save-buffer resolves" #t (if (command-lookup 'save-buffer) #t #f))

(let ((buffer (get-buffer-create "fundamental-test")))
  (set-buffer buffer)
  (fundamental-mode)
  (check "fundamental keeps global C-j" 'newline (lookup-key-exact "C-j"))
  (check "fundamental clears indent fn" #f (indent-line-function))
  (kill-buffer-object buffer))

;; --- indentation ---------------------------------------------------------

(reset-buffer! "(define (f)\n1\n)\n")
(goto-char (line-start 1))
(scm-indent-line)
(goto-char (line-start 2))
(scm-indent-line)
(check "define body and close"
       "(define (f)\n  1\n)\n"
       (buffer-text (current-buffer)))

(reset-buffer! "(let ((a 1)\n(b 2))\nbody)\n")
(goto-char (line-start 1))
(scm-indent-line)
(goto-char (line-start 2))
(scm-indent-line)
(check "let bindings and body"
       "(let ((a 1)\n      (b 2))\n  body)\n"
       (buffer-text (current-buffer)))

(reset-buffer! "(if test\nthen\nelse)\n")
(goto-char (line-start 1))
(scm-indent-line)
(goto-char (line-start 2))
(scm-indent-line)
(check "if then/else"
       "(if test\n    then\n  else)\n"
       (buffer-text (current-buffer)))

(reset-buffer! "(define (f)\n1\n    )\n")
(goto-char 0)
(set-mark-command)
(goto-char (point-max))
(indent-region)
(check "indent region"
       "(define (f)\n  1\n)\n"
       (buffer-text (current-buffer)))

(reset-buffer! "(cond (a 1)\n(b 2))\n")
(goto-char (line-start 1))
(scm-indent-line)
(check "cond clauses align"
       "(cond (a 1)\n      (b 2))\n"
       (buffer-text (current-buffer)))

(reset-buffer! "(define (foo x))")
(goto-char (- (point-max) 1))
(newline-and-indent)
(check "newline before close keeps body column"
       "(define (foo x)\n  )"
       (buffer-text (current-buffer)))

(reset-buffer! "(define (f)")
(goto-char (point-max))
(handle-key "C-m")
(check "RET auto-indents in code"
       "(define (f)\n  "
       (buffer-text (current-buffer)))

;; --- electric pairs ------------------------------------------------------

(reset-buffer! "")
(handle-key "(")
(check "open paren pairs" "()" (buffer-text (current-buffer)))
(check "point stays inside pair" 1 (point))
(handle-key ")")
(check "close paren skips" "()" (buffer-text (current-buffer)))
(check "point after skipped close" 2 (point))

(reset-buffer! "")
(handle-key "(")
(delete-backward-char)
(check "backspace deletes pair" "" (buffer-text (current-buffer)))

;; --- comments ------------------------------------------------------------

(reset-buffer! "(foo)\n(bar)\n")
(comment-dwim)
(check "comment line" "; (foo)\n(bar)\n" (buffer-text (current-buffer)))
(comment-dwim)
(check "uncomment line" "(foo)\n(bar)\n" (buffer-text (current-buffer)))

;; --- sexp navigation -----------------------------------------------------

(reset-buffer! "(a b) c")
(forward-sexp)
(check "forward sexp" 5 (point))
(backward-sexp)
(check "backward sexp" 0 (point))
(kill-sexp)
(check "kill sexp" " c" (buffer-text (current-buffer)))

;; --- evaluation ----------------------------------------------------------

(reset-buffer! "(define scm-probe-value 41)\n")
(goto-char 0)
(eval-defun)
(check "eval-defun defines" 41 (eval 'scm-probe-value))

(reset-buffer! "(define scm-region-value 5)\n(+ scm-region-value 1)")
(goto-char 0)
(set-mark-command)
(goto-char (point-max))
(eval-region)
(check "eval-region defines" 5 (eval 'scm-region-value))

(reset-buffer! "(+ 1 2)")
(goto-char (point-max))
(eval-last-sexp)
(check "eval-last-sexp message" "=> 3" (current-message))

(reset-buffer! "(a [b])")
(goto-char 0)
(match-paren)
(check "match paren forward" 6 (point))
(goto-char 6)
(match-paren)
(check "match paren backward" 0 (point))

(reset-buffer! "\"()\"")
(goto-char 1)
(match-paren)
(check "match-paren ignores strings" 1 (point))

(reset-buffer! "(a")
(check-parens)
(check "check-parens reports"
       #t
       (if (string-prefix? "Unbalanced" (current-message)) #t #f))

;; --- auto mode -----------------------------------------------------------

(let ((buffer (get-buffer-create "scm-auto-mode-test")))
  (set-buffer buffer)
  (set-buffer-file-name! buffer "target/test-work/auto.scm")
  (set-auto-mode)
  (check "scm auto mode" 'scm-mode (major-mode))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "name-auto-mode.scm")))
  (set-buffer buffer)
  (set-auto-mode)
  (check "buffer-name auto mode" 'scm-mode (major-mode))
  (kill-buffer-object buffer))

(message (string-append "scm tests passed: "
                        (number->string *checks*)
                        " checks"))
