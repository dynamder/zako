;;; D4: the region works in both directions.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(insert "abc def")
(end-of-line)
(set-mark-command)
(beginning-of-buffer)
(kill-region)
(check-buffer "reverse region" "")
