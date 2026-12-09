;;; D3: C-@ sets the mark, C-e moves, C-w kills the region.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(insert "hello world")
(beginning-of-line)
(set-mark-command)
(check-echo "mark set" "Mark set")
(end-of-line)
(kill-region)
(check-buffer "killed region" "")
