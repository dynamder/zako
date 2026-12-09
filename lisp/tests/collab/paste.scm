;;; A paste event keeps its line breaks.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "line one\nline two")
(check-buffer "paste text" "line one\nline two")
(check-point "paste point" 2 9)
