;;; Regression for #44: kill-sexp copies the source projection, so an inline
;;; virtual hint never reaches the kill ring.

(test-start "kill-sexp-excludes-virtual-text")

(let ((buffer (get-buffer-create "issue-44-target")))
  (set-buffer buffer)
  (insert "(a b) c")
  (scm-mode)
  (goto-char 0)
  (virtual-insert buffer 2 "XY" "" #f #f)
  (check "display contains the virtual hint" "(aXY b) c" (buffer-text buffer))
  (kill-sexp)
  (check "kill-sexp excludes virtual text" "(a b)" (kill-ring-ref 0))
  (check-buffer "kill-sexp removes the real sexp" " c")
  (kill-buffer-object buffer))
