;;; Out-of-range marker positions are clamped or rejected instead of overflowing.

(test-start "marker-overflow")
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abc")
(define b (current-buffer))
(%buffer-add-marker! b -1 #f)
(%buffer-insert! b 0 "x")
(check-buffer "insert after bad marker" "xabc")
