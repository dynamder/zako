;;; Regression for #45: doc-quit fails when the manual's return buffer was killed

(test-start "doc-quit-after-return-buffer-killed")

(set-buffer (find-buffer "*scratch*"))
(doc-open-manual)
(kill-buffer-force "*scratch*")
(define result
  (with-handler (lambda (error) (value->string error))
                (doc-quit)
                'quit))
(check "doc-quit left the manual without an error" 'quit result)
(check "the manual is no longer current" #f (doc-current-node))
