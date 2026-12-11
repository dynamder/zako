;;; BUG: marker positions are not validated; an out-of-range position must be
;;; clamped/rejected rather than overflowing an internal offset.

(test-start "04-marker-overflow")
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abc")
(define b (current-buffer))
(%buffer-add-marker! b -1 #f)
(%buffer-insert! b 0 "x")
(check-buffer "insert after bad marker" "xabc")
