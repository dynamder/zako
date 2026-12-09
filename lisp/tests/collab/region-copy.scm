;;; D3: M-w copies the region and C-y inserts the copied text at point.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abc def")
(beginning-of-line)
(set-mark-command)
(forward-word)
(copy-region)
(check-echo "saved region" "Saved region")
(end-of-buffer)
(yank)
(check-buffer "yank copied region" "abc defabc")
