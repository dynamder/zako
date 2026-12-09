;;; D3: C-@ sets the mark, C-e moves, C-w kills the region.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(type "hello world")
(press "C-a")
(press "C-@")
(check-echo "mark set" "Mark set")
(press "C-e")
(press "C-w")
(check-buffer "killed region" "")
