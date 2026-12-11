;;; BUG: the mark is a plain position, so it does not move when text is
;;; inserted before it; it must behave as a marker.

(test-start "12-mark-not-marker")
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abcdef")
(goto-char 6)
(set-mark-command)
(goto-char 0)
(insert "XY")
(check "mark moves with insertion" 8 (mark))
(check "region after insertion" (list 2 8) (region))
(kill-region)
(check-buffer "killed region text" "XY")
