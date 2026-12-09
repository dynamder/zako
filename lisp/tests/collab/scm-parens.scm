;;; I8/I9: C-c C-k reports the unmatched position; C-c C-p jumps both ways.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "(a [b])")
(goto-char 0)

(match-paren)
(check-point "jump forward" 1 7)
(match-paren)
(check-point "jump back" 1 1)

(delete-region 0 (point-max))
(insert "(a")
(check-parens)
(check-echo "unbalanced" "Unbalanced paren at line 1")
(check-point "point at unmatched open" 1 1)

(goto-char (point-max))
(insert ")")
(check-parens)
(check-echo "balanced" "Parens balance")
