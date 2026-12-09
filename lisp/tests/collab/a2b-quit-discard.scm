;;; A2: answering "n" on a modified buffer discards it and exits.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "scratch")

(check "quit" 'quit (save-buffers-and-quit "n" '()))
(check "quitting" #t (%quit?))
