;;; B5: C-f crosses one grapheme.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(type "你好 world")
(press "C-a")
(press "C-f")
(check-point "one grapheme" 1 2)
