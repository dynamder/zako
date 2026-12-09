;;; D4: the region works in both directions.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(type "abc def")
(press "C-e")
(press "C-@")
(press "M-<")
(press "C-w")
(check-buffer "reverse region" "")
