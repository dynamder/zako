;;; The frame is 24 rows: 23 is the mode-line, 24 the echo area.

(set-buffer (find-buffer "*scratch*"))
(check-frame-row "mode line" 23 " *scratch*  Scheme  L1:1  -")
(check-frame-row "hint" 24 "zako 0.1  C-x C-f open  C-x C-s save  C-x C-c quit  M-x commands")
