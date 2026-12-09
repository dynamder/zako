;;; D1: self-insert, movement, Backspace, C-d and the end-of-buffer message.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(insert "abc")
(check-line "self insert" 1 "abc")
(check-point "point after insert" 1 4)

(beginning-of-line)
(check-point "beginning of line" 1 1)

(end-of-line)
(check-point "end of line" 1 4)

(delete-backward-char)
(check-line "backspace" 1 "ab")

(delete-char)
(check-echo "end of buffer" "End of buffer")

(backward-char)
(delete-char)
(check-line "delete char" 1 "a")
(check-point "point after delete" 1 2)
