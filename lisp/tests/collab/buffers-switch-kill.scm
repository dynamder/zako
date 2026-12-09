;;; E9: switching by name; killing the current buffer falls back to
;;; *scratch*, and the killed buffer's sibling is still reachable.

(set-buffer (get-buffer-create "session-buffer-a.txt"))
(maybe-set-auto-mode-for-name)
(delete-region 0 (point-max))
(insert "aaa")

(set-buffer (get-buffer-create "session-buffer-b.txt"))
(maybe-set-auto-mode-for-name)
(delete-region 0 (point-max))
(insert "bbb")

(switch-to-buffer "session-buffer-a.txt")
(%session-focus-buffer! (current-buffer))
(check-line "a line" 1 "aaa")
(check-mode-line "a mode line" " session-buffer-a.txt  Text  L1:4  *")

(kill-buffer-force "session-buffer-a.txt")
(check-mode-line "scratch after kill" " *scratch*  Scheme  L1:1  -")

(switch-to-buffer "session-buffer-b.txt")
(%session-focus-buffer! (current-buffer))
(check-line "b line" 1 "bbb")
(check-mode-line "b mode line" " session-buffer-b.txt  Text  L1:4  *")
