;;; B1: CJK input advances point one grapheme at a time.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "你好世界")
(check-buffer "cjk text" "你好世界")
(check-point "point after cjk" 1 5)
