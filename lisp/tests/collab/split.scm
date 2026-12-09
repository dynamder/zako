;;; C-x 2 splits, C-x o moves to the other window, and typing there edits the
;;; same *scratch* buffer.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(insert "hello")
(split-window-below)
(other-window)
(insert "TWO")
(check-buffer "typed in other window" "helloTWO")
