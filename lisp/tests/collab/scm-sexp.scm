;;; I6: C-M-f/b move over sexps; C-M-k kills one and C-y yanks it back.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "(a b) c")
(goto-char 0)

(press "C-M-f")
(check-point "forward sexp" 1 6)
(press "C-M-b")
(check-point "backward sexp" 1 1)
(press "C-M-k")
(check-buffer "killed sexp" " c")
(press "C-y")
(check-buffer "yanked sexp" "(a b) c")
