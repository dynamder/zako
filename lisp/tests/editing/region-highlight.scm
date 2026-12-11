;;; The mode line shows the active region size and C-g clears the mark.

(let ((buffer (get-buffer-create "region")))
  (set-buffer buffer)
  (insert "abcdef")
  (%session-focus-buffer! buffer)
  (goto-char 0)
  (set-mark-command)
  (goto-char 3)

  (check-mode-line "mode line region size"
                   " region  fundamental-mode  L1:4  *  R:3")

  (keyboard-quit)
  (check "mark cleared" #f (mark))
  (check-mode-line "mode line region size gone"
                   " region  fundamental-mode  L1:4  *"))
