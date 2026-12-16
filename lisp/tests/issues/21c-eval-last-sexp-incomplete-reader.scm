;;; Regression for #21 follow-up: eval-last-sexp on an incomplete sexp does not poison the reader

(test-start "eval-last-sexp-incomplete-reader")

(let ((buffer (get-buffer-create "issue-21c-last-sexp")))
  (set-buffer buffer)
  (insert "(define issue-21c-b 1")
  (scm-mode)
  (goto-char (point-max))
  (with-handler (lambda (error) (error-message (value->string error)))
                (eval-last-sexp))
  (check "incomplete eval-last-sexp reports an EOF error"
         #t
         (string-contains? (string-upcase (current-message)) "EOF"))
  (check "reader still parses valid text after eval-last-sexp error"
         42
         (read (open-input-string "42")))
  (kill-buffer-object buffer))
