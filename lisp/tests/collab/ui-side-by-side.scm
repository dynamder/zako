;;; F1: side-by-side windows compose into one screen row; face lookups use each
;;; window's own x offset.

(set-buffer (find-buffer "*scratch*"))
(split-window-right)
(refresh-modelines)

(check-window "left" 1 1 1 40 23 "*scratch*" "unselected")
(check-window "right" 2 41 1 40 23 "*scratch*" "selected")
(check-face "left mode line" 23 1 "mode-line-inactive")
(check-face "right mode line" 23 41 "mode-line")
(check-cursor "right cursor" 41 1)
