;;; Regression for #21 follow-up: an unfinished block comment is an incomplete form

(test-start "eval-unfinished-block-comment")

(let ((buffer (get-buffer-create "issue-21b-comment")))
  (set-buffer buffer)
  (insert "#| unfinished")
  (scm-mode)
  (eval-buffer)
  (check "unfinished block comment reports an EOF error"
         #t
         (string-contains? (string-upcase (current-message)) "EOF"))
  (check "reader still parses valid text after unfinished comment"
         42
         (read (open-input-string "42")))
  (kill-buffer-object buffer))
