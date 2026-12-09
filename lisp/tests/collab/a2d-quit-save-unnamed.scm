;;; A2: answering "y" for an unnamed buffer saves it to the supplied path,
;;; then exits.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "scratch")

(check "quit" 'quit (save-buffers-and-quit "y" '("target/session-unnamed-save.txt")))
(check "quitting" #t (%quit?))
(check "saved bytes" "scratch" (file-text "target/session-unnamed-save.txt"))
