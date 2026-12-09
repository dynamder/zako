;;; The mode-line shows buffer, mode, point and the modified flag.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "x")
(refresh-modelines)
(check-mode-line "mode line" " *scratch*  Scheme  L1:2  *")
