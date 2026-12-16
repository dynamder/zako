;;; Regression for #22 follow-up: Replace/fold spans never truncate or invent eval source

(test-start "eval-replaced-source")

(let ((buffer (get-buffer-create "issue-22b-q")))
  (set-buffer buffer)
  (insert "(define p 1) (define q 2)")
  (scm-mode)
  (virtual-replace buffer 0 20 "…" "" #f #t)
  (goto-char 1)
  (eval-defun)
  (check "eval-defun defines only the form at point" 2 (eval 'q))
  (check "eval-defun does not evaluate the replaced form"
         #f
         (with-handler (lambda (error) #f) (eval 'p)))
  (eval-buffer)
  (check "eval-buffer evaluates both source forms"
         "Evaluated 2 form(s)"
         (current-message))
  (check "eval-buffer defines both source bindings"
         (list 1 2)
         (list (eval 'p) (eval 'q)))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "issue-22b-region")))
  (set-buffer buffer)
  (insert "(define p 1) (define q 2)")
  (scm-mode)
  (virtual-replace buffer 0 20 "…" "" #f #t)
  (goto-char 0)
  (set-mark-command)
  (goto-char (point-max))
  (eval-region)
  (check "eval-region evaluates hidden source forms"
         "Evaluated 2 form(s)"
         (current-message))
  (check "eval-region defines both bindings"
         (list 1 2)
         (list (eval 'p) (eval 'q)))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "issue-22b-unicode")))
  (set-buffer buffer)
  (insert "(define 你好 1)\n\n(define 世界 2)")
  (scm-mode)
  (goto-char 0)
  (eval-defun)
  (eval-buffer)
  (check "eval-buffer handles Unicode source"
         (list 1 2)
         (list (eval '你好) (eval '世界)))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "issue-22b-line")))
  (set-buffer buffer)
  (insert "(define ok 1)\n\n(car 1)")
  (scm-mode)
  (eval-buffer)
  (check "eval error reports the form's line, not trailing whitespace"
         "Eval error at line 3: car expected a list or pair, found: 1"
         (current-message))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "issue-22b-last-sexp-replace-line")))
  (set-buffer buffer)
  (insert "(define ok 1)\n(car 1)")
  (scm-mode)
  (virtual-replace buffer 0 14 "…" "" #f #t)
  (check-buffer "replace hides the preceding line" "…(car 1)")
  (goto-char (point-max))
  (eval-last-sexp)
  (check "eval-last-sexp reports the source line after a Replace"
         "Eval error at line 2: car expected a list or pair, found: 1"
         (current-message))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "issue-22b-last-sexp-replace-newline")))
  (set-buffer buffer)
  (insert "(define ok 1)\n(car 1)")
  (scm-mode)
  (virtual-replace buffer 0 13 "x\ny" "" #f #t)
  (check-buffer "replace adds a display line" "x\ny\n(car 1)")
  (goto-char (point-max))
  (eval-last-sexp)
  (check "eval-last-sexp ignores newlines added by Replace"
         "Eval error at line 2: car expected a list or pair, found: 1"
         (current-message))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "issue-22b-last-sexp-insert-line")))
  (set-buffer buffer)
  (insert "(define ok 1)\n(car 1)")
  (scm-mode)
  (virtual-insert buffer 14 "\n" "" #f #f)
  (check-buffer "insert adds a display line" "(define ok 1)\n\n(car 1)")
  (goto-char (point-max))
  (eval-last-sexp)
  (check "eval-last-sexp ignores newlines inserted by Insert"
         "Eval error at line 2: car expected a list or pair, found: 1"
         (current-message))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "issue-22b-last-sexp-eof-replace")))
  (set-buffer buffer)
  (insert " \n#| unfinished")
  (scm-mode)
  (virtual-replace buffer 0 2 "…" "" #f #t)
  (check-buffer "replace hides the line before an unfinished comment"
                "…#| unfinished")
  (goto-char (point-max))
  (eval-last-sexp)
  (check "unfinished comment reports the source line after a Replace"
         "Eval error at line 2: Unexpected EOF"
         (current-message))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "issue-22b-last-sexp-eof-insert")))
  (set-buffer buffer)
  (insert "#| unfinished")
  (scm-mode)
  (virtual-insert buffer 0 "\n" "" #f #f)
  (check-buffer "insert adds a line before an unfinished comment"
                "\n#| unfinished")
  (goto-char (point-max))
  (eval-last-sexp)
  (check "unfinished comment reports the source line after an Insert"
         "Eval error at line 1: Unexpected EOF"
         (current-message))
  (kill-buffer-object buffer))
