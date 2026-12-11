;;; The frame is 24 rows: 23 is the mode-line, 24 the echo area.

(set-buffer (find-buffer "*scratch*"))
(check-frame-row "mode line" 23 " *scratch*  Scheme  L1:1  -")
(check-frame-row "hint" 24 (zako-banner))
