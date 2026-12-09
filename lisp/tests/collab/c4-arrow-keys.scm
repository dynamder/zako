;;; C4: arrow keys move point.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert-file-contents "lisp/tests/fixtures/lines-100.txt")
(goto-char 0)
(press "Down")
(check-point "down arrow" 2 1)
