;;; eval-last-sexp reports an unfinished block comment as EOF.

(test-start "eval-last-sexp-unfinished-comment")

(let ((buffer (get-buffer-create "eval-last-sexp-comment")))
  (set-buffer buffer)
  (%buffer-set-text! buffer "#| unfinished")
  (scm-mode)
  (goto-char (point-max))
  (eval-last-sexp)
  (check "unfinished block comment reports an EOF error"
         #t
         (string-contains? (string-upcase (current-message)) "EOF"))
  (check "reader alive after eval-last-sexp comment error"
         42
         (read (open-input-string "42")))
  (kill-buffer-object buffer))
