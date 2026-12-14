;;; Regression for #22 follow-up: Replace/fold spans never truncate or invent eval source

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
