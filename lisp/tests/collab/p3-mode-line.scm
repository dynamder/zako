;;; P3: each window renders the Scheme-written mode line with the selected or
;;; inactive face, and the text follows edits.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "x")
(refresh-modelines)
(check-mode-line "mode line after edit" " *scratch*  Scheme  L1:2  *")

(split-window-below)
(refresh-modelines)
(check-frame-row "upper mode line" 11 " *scratch*  Scheme  L1:2  *")
(check-frame-row "lower mode line" 23 " *scratch*  Scheme  L1:2  *")
(check-face "upper inactive" 11 1 "mode-line-inactive")
(check-face "lower selected" 23 1 "mode-line")

(other-window)
(refresh-modelines)
(check-face "upper selected" 11 1 "mode-line")
(check-face "lower inactive" 23 1 "mode-line-inactive")

(delete-other-windows)
(refresh-modelines)
(check-face "single selected" 23 1 "mode-line")
