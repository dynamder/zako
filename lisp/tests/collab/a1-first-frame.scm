;;; A1: the first frame is an empty *scratch* buffer with the hint line.

(set-buffer (find-buffer "*scratch*"))
(check-buffer "empty scratch" "")
(check-mode-line "mode line" " *scratch*  Scheme  L1:1  -")
(check-frame-row "mode line row" 23 " *scratch*  Scheme  L1:1  -")
(check-frame-row "hint row" 24 "zako 0.1  C-x C-f open  C-x C-s save  C-x C-c quit  M-x commands")
(check-snapshot "a1-first-frame")
