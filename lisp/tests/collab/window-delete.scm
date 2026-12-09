;;; F3: C-x 0 deletes the selected window; C-x 1 collapses a split.

(set-buffer (find-buffer "*scratch*"))
(press "C-x 3")
(check-window "left" 1 1 1 40 23 "*scratch*" "unselected")
(check-window "right" 2 41 1 40 23 "*scratch*" "selected")

(press "C-x 0")
(check-window "after delete" 1 1 1 80 23 "*scratch*" "selected")

(press "C-x 2")
(press "C-x 1")
(check-window "collapsed" 1 1 1 80 23 "*scratch*" "selected")
