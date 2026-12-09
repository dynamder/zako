;;; C-x kill and yank: C-w removes the region and C-y puts it back.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(insert "hello")
(beginning-of-line)
(set-mark-command)
(end-of-line)
(kill-region)
(yank)
(check-buffer "kill and yank" "hello")
