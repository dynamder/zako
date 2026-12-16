;;; Regression for #22: eval-defun/eval-buffer evaluate display text instead of source

(test-start "eval-uses-source-not-display")

(let ((buffer (get-buffer-create "issue-22-virtual.scm")))
  (set-buffer buffer)
  (insert "(define issue-22-x 1)")
  (scm-mode)
  (define source (buffer-text buffer))
  (define position (string-length "(define issue-22-x "))
  (%virtual-insert buffer position "2" "" #t #t)
  (check "display text carries the injected digit"
         "(define issue-22-x 21)"
         (buffer-text buffer))
  (check "source text is untouched" source (%source-text buffer))
  (goto-char 0)
  (eval-defun)
  (check "eval-defun evaluated the source, not the display"
         1
         (eval 'issue-22-x))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "issue-22-buffer.scm")))
  (set-buffer buffer)
  (insert "(define issue-22-y 1)")
  (scm-mode)
  (define position (string-length "(define issue-22-y "))
  (%virtual-insert buffer position "2" "" #t #t)
  (goto-char 0)
  (eval-buffer)
  (check "eval-buffer evaluated the source, not the display"
         1
         (eval 'issue-22-y))
  (kill-buffer-object buffer))
