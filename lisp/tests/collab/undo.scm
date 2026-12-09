;;; A run of self-inserts groups into one undo step.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(type "abc")
(check-buffer "insert run" "abc")

(press "C-x u")
(check-buffer "undo run" "")
