;;; D4: killing a region clears the mark, so a second C-w reports that no mark
;;; is set instead of reusing the old region.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(insert "abc")
(beginning-of-line)
(set-mark-command)
(end-of-line)
(kill-region)
(check-buffer "region killed" "")

(kill-region)
(check-echo "no mark" "No mark set")
