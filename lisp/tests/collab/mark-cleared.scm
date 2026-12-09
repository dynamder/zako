;;; D4: killing a region clears the mark, so a second C-w reports that no mark
;;; is set instead of reusing the old region.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(type "abc")
(press "C-a")
(press "C-@")
(press "C-e")
(press "C-w")
(check-buffer "region killed" "")

(press "C-w")
(check-echo "no mark" "No mark set")
