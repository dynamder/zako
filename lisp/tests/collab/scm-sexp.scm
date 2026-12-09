;;; I6: C-M-f/b move over sexps; C-M-k kills one and C-y yanks it back.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "(a b) c")
(goto-char 0)

(forward-sexp)
(check-point "forward sexp" 1 6)
(backward-sexp)
(check-point "backward sexp" 1 1)
(kill-sexp)
(check-buffer "killed sexp" " c")
(yank)
(check-buffer "yanked sexp" "(a b) c")
