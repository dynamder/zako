;;; Pair insertion/skip, Backspace between a pair, and no pairing inside
;;; strings or comments.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(self-insert "(")
(check-buffer "pair inserted" "()")
(check-point "point inside pair" 1 2)
(self-insert ")")
(check-buffer "close skipped" "()")
(check-point "point after pair" 1 3)

(delete-region 0 (point-max))
(self-insert "(")
(delete-backward-char)
(check-buffer "backspace removes pair" "")

(delete-region 0 (point-max))
(self-insert "\"")
(self-insert "h")
(self-insert "i")
(self-insert "\"")
(check-buffer "closing quote skipped" "\"hi\"")
(check-point "point after string" 1 5)

(delete-region 0 (point-max))
(for-each self-insert
          (list "(" "m" "e" "s" "s" "a" "g" "e" " " "\""
                "h" "i" "\"" ")"))
(check-buffer "form with string closes cleanly" "(message \"hi\")")
(check-point "point after form" 1 15)

(delete-region 0 (point-max))
(self-insert "\"")
(self-insert "(")
(check-buffer "no pair in string" "\"(\"")

(delete-region 0 (point-max))
(self-insert ";")
(self-insert " ")
(self-insert "(")
(check-buffer "no pair in comment" "; (")
