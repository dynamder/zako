;;; I2: self-insert with electric-pair-mode inserts a pair, and a closing
;;; delimiter skips the existing one.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(self-insert "(")
(check-line "pair inserted" 1 "()")
(check-point "point inside pair" 1 2)

(self-insert ")")
(check-line "close skipped" 1 "()")
(check-point "point after pair" 1 3)
