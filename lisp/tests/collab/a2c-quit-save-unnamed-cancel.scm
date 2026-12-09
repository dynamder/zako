;;; A2: answering "y" for an unnamed buffer with an empty path cancels the
;;; quit and keeps the modified buffer around.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "scratch")

(check "canceled" 'canceled (save-buffers-and-quit "y" '("")))
(check "quit canceled message" "Quit canceled" (current-message))
(check "still running" #f (%quit?))
(check-buffer "buffer kept" "scratch")
