;;; D6: recenter puts point in the middle when it can scroll; at the buffer
;;; edges the view stops at the edge.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert-file-contents "lisp/tests/fixtures/lines-100.txt")
(goto-char (car (line-bounds 49)))

(recenter-top-bottom)
(%redisplay)
(check-frame-row "centered line 50" 12 "line 50")
(check-cursor "centered cursor" 1 12)

(beginning-of-buffer)
(recenter-top-bottom)
(%redisplay)
(check-frame-row "top line 01" 1 "line 01")
(check-cursor "top cursor" 1 1)

(end-of-buffer)
(check-point "end of buffer" 101 1)
(recenter-top-bottom)
(%redisplay)
(check-frame-row "last line 100" 11 "line 100")
(check-frame-row "empty trailing line" 12 "")
(check-cursor "bottom cursor" 1 12)
