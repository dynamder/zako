;;; F1/F3: C-x 2 gives each window a mode-line; C-x 1 restores a single one.

(set-buffer (find-buffer "*scratch*"))
(press "C-x 2")
(refresh-modelines)
(check-frame-row "upper mode line" 11 " *scratch*  Scheme  L1:1  -")
(check-frame-row "lower mode line" 23 " *scratch*  Scheme  L1:1  -")

(press "C-x 1")
(refresh-modelines)
(check-frame-row "upper row cleared" 11 "")
(check-frame-row "lower mode line remains" 23 " *scratch*  Scheme  L1:1  -")
