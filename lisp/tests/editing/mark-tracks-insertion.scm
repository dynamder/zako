;;; The mark advances when text is inserted before it.

(test-start "mark-tracks-insertion")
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
