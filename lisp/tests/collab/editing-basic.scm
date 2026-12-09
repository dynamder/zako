;;; D1: self-insert, movement, Backspace, C-d and the end-of-buffer message.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(type "abc")
(check-line "self insert" 1 "abc")
(check-point "point after insert" 1 4)

(press "C-a")
(check-point "beginning of line" 1 1)

(press "C-e")
(check-point "end of line" 1 4)

(press "Backspace")
(check-line "backspace" 1 "ab")

(press "C-d")
(check-echo "end of buffer" "End of buffer")

(press "C-b")
(press "C-d")
(check-line "delete char" 1 "a")
(check-point "point after delete" 1 2)
