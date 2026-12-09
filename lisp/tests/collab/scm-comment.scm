;;; I5: M-; toggles one line, and toggles every line in the active region.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "(foo)\n(bar)\n")
(goto-char 0)

(press "M-;")
(check-buffer "comment line" "; (foo)\n(bar)\n")

(press "M-;")
(check-buffer "uncomment line" "(foo)\n(bar)\n")

(press "C-@")
(press "C-n")
(press "M-;")
(check-buffer "comment region" "; (foo)\n; (bar)\n")

(press "M-;")
(check-buffer "uncomment region" "(foo)\n(bar)\n")
