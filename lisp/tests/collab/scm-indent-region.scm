;;; I10: C-c C-i reindents every line of the active region.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "(define (f)\n1\n    )\n")
(goto-char 0)
(press "C-@")
(press "M->")
(press "C-c C-i")
(check-buffer "indent region" "(define (f)\n  1\n)\n")
