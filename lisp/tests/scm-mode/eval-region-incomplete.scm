;;; eval-region rejects unfinished comments and truncated forms.

(test-start "eval-region-incomplete")

(define (select-all)
  (goto-char 0)
  (set-mark-command)
  (goto-char (point-max)))

(let ((buffer (get-buffer-create "eval-region-unfinished-comment")))
  (set-buffer buffer)
  (%buffer-set-text! buffer "#| unfinished")
  (scm-mode)
  (select-all)
  (eval-region)
  (check "unfinished comment reports an EOF error"
         "Eval error at line 1: Unexpected EOF"
         (current-message))
  (check "reader alive after unfinished comment"
         42
         (read (open-input-string "42")))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "eval-region-truncated-form")))
  (set-buffer buffer)
  (%buffer-set-text! buffer "(define eval-region-truncated 1)")
  (scm-mode)
  (goto-char 0)
  (set-mark-command)
  (goto-char 10)
  (eval-region)
  (check "truncated form reports an EOF error"
         "Eval error at line 1: Unexpected EOF"
         (current-message))
  (check "reader alive after truncated form"
         43
         (read (open-input-string "43")))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "eval-region-comments-only")))
  (set-buffer buffer)
  (%buffer-set-text! buffer ";; only comments\n")
  (scm-mode)
  (select-all)
  (eval-region)
  (check "complete comments report zero forms"
         "Evaluated 0 form(s)"
         (current-message))
  (kill-buffer-object buffer))
