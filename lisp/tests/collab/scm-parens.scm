;;; I8/I9: C-c C-k reports the unmatched position; C-c C-p jumps both ways.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "(a [b])")
(goto-char 0)

(press "C-c C-p")
(check-point "jump forward" 1 7)
(press "C-c C-p")
(check-point "jump back" 1 1)

(delete-region 0 (point-max))
(insert "(a")
(press "C-c C-k")
(check-echo "unbalanced" "Unbalanced paren at line 1")
(check-point "point at unmatched open" 1 1)

(goto-char (point-max))
(insert ")")
(press "C-c C-k")
(check-echo "balanced" "Parens balance")
