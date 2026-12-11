;;; Type CJK + ASCII, delete a grapheme, then append.
;;; Covers both sessions/typing.zkeys and keys/typing.zkeys.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(insert "hello 你好")
(check-line "typed line" 1 "hello 你好")

(beginning-of-line)
(delete-char)
(check-line "delete first grapheme" 1 "ello 你好")

(end-of-line)
(insert "!")
(check-buffer "appended" "ello 你好!")
