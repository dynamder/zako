;;; A run of self-inserts groups into one undo step.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(insert "abc")
(check-buffer "insert run" "abc")

(undo)
(check-buffer "undo run" "")
