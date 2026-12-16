;;; A datum comment containing "#|" is complete and does not truncate eval.

(test-start "eval-datum-comment-block-text")

(let ((buffer (get-buffer-create "eval-datum-comment-string")))
  (set-buffer buffer)
  (%buffer-set-text! buffer "#;(foo \"#|\")")
  (scm-mode)
  (goto-char (point-max))
  (let ((state (%parse-partial-sexp buffer (point-max))))
    (check "complete datum comment is not a comment" #f (vector-ref state 3))
    (check "complete datum comment is terminated" #f (vector-ref state 8)))
  (eval-buffer)
  (check "datum comment alone evaluates zero forms"
         "Evaluated 0 form(s)"
         (current-message))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "eval-datum-comment-after-form")))
  (set-buffer buffer)
  (%buffer-set-text! buffer "(define eval-datum-value 1)\n#;(foo \"#|\")")
  (scm-mode)
  (eval-buffer)
  (check "datum comment after a form evaluates one form"
         "Evaluated 1 form(s)"
         (current-message))
  (check "form before datum comment is defined" 1 (eval 'eval-datum-value))
  (kill-buffer-object buffer))
