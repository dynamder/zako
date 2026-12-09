;;; I4: pair insertion/skip, Backspace between a pair, and no pairing inside
;;; strings or comments.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(type "(")
(check-buffer "pair inserted" "()")
(check-point "point inside pair" 1 2)
(type ")")
(check-buffer "close skipped" "()")
(check-point "point after pair" 1 3)

(delete-region 0 (point-max))
(type "(")
(press "Backspace")
(check-buffer "backspace removes pair" "")

(delete-region 0 (point-max))
(type "\"")
(type "(")
(check-buffer "no pair in string" "\"(\"")

(delete-region 0 (point-max))
(type "; ")
(type "(")
(check-buffer "no pair in comment" "; (")
