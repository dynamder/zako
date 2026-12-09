;;; B5: C-f crosses one grapheme.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "你好 world")
(beginning-of-line)
(forward-char)
(check-point "one grapheme" 1 2)
