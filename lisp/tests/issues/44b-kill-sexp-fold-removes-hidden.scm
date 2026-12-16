;;; Regression for #44 follow-up: killing a folded sexp removes its hidden source too

(test-start "kill-sexp-fold-removes-hidden")

(let ((buffer (get-buffer-create "issue-44b-fold")))
  (set-buffer buffer)
  (insert "(a (b c) d)")
  (scm-mode)
  (virtual-replace buffer 3 8 "…" "" #f #t)
  (goto-char 0)
  (kill-sexp)
  (check "kill-sexp copies the full source projection"
         "(a (b c) d)"
         (kill-ring-ref 0))
  (check "kill-sexp removes the folded display" "" (buffer-text buffer))
  (check "kill-sexp removes the hidden source" "" (source-text buffer))
  (check "kill-sexp leaves no zero-width hidden span" 0 (vector-length (virtual-spans buffer)))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "issue-44b-delete")))
  (set-buffer buffer)
  (insert "(a (b c) d)")
  (scm-mode)
  (virtual-replace buffer 3 8 "…" "" #f #t)
  (goto-char 0)
  (delete-region 0 (point-max))
  (check "delete-region keeps the replaced span visible" "…" (buffer-text buffer))
  (check "delete-region does not leave invisible source" "(b c)" (source-text buffer))
  (check "delete-region preserves a non-empty replace span"
         #(#(0 0 1 #true))
         (virtual-spans buffer))
  (kill-buffer-object buffer))
