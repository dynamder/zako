;;; C-j starts a new indented line; the typed form keeps its parens.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(end-of-line)
(newline-and-indent)
(insert "(+ x 1))")
(check-buffer "newline and type" "\n(+ x 1))")
