;;; C6/F1/F4: split rectangles and selected faces.

(set-buffer (find-buffer "*scratch*"))
(split-window-below)
(refresh-modelines)
(check-window "upper" 1 1 1 80 11 "*scratch*" "unselected")
(check-window "lower" 2 1 12 80 12 "*scratch*" "selected")
(check-face "upper inactive" 11 1 "mode-line-inactive")
(check-face "lower selected" 23 1 "mode-line")

(other-window)
(refresh-modelines)
(check-window "upper selected" 1 1 1 80 11 "*scratch*" "selected")
(check-window "lower unselected" 2 1 12 80 12 "*scratch*" "unselected")

(other-window)
(refresh-modelines)
(check-window "upper again" 1 1 1 80 11 "*scratch*" "unselected")
(check-window "lower again" 2 1 12 80 12 "*scratch*" "selected")

(%resize-frame! 40 20)
(refresh-modelines)
(check-window "narrow upper" 1 1 1 40 9 "*scratch*" "unselected")
(check-window "narrow lower" 2 1 10 40 10 "*scratch*" "selected")
(check-cursor "narrow cursor" 1 10)
