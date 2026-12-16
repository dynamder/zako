;;; Regression for #21: eval-buffer on incomplete text reports success and poisons the Steel reader

(test-start "incomplete-eval-buffer-reports-success")

(let ((buffer (get-buffer-create "issue-21-incomplete")))
  (set-buffer buffer)
  (insert "(define issue-21-a 1)\n(define issue-21-b 2")
  (scm-mode)
  (goto-char 0)
  (define reported
    (with-handler (lambda (error) (value->string error))
                  (eval-buffer)
                  (current-message)))
  (check "incomplete form reports an EOF error"
         #t
         (string-contains? (string-upcase reported) "EOF"))
  (check "reader still parses valid text"
         42
         (read (open-input-string "42")))
  (kill-buffer-object buffer))
