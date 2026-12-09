;;; Type CJK + ASCII, delete a grapheme, then append.
;;; Covers both sessions/typing.zkeys and keys/typing.zkeys.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(type "hello 你好")
(check-line "typed line" 1 "hello 你好")

(press "C-a")
(press "C-d")
(check-line "delete first grapheme" 1 "ello 你好")

(press "C-e")
(type "!")
(check-buffer "appended" "ello 你好!")
