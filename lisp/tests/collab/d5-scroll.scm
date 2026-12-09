;;; D5: C-v scrolls the view; the last context lines overlap the new view.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert-file-contents "lisp/tests/fixtures/lines-100.txt")
(goto-char 0)
(%redisplay)

(check-frame-row "line 21" 21 "line 21")
(check-frame-row "line 22" 22 "line 22")

(press "C-v")
(%redisplay)
(check-frame-row "scrolled line 21" 1 "line 21")
(check-frame-row "scrolled line 22" 2 "line 22")
(check-point "point after scroll" 21 1)
