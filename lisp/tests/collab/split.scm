;;; C-x 2 splits, C-x o moves to the other window, and typing there edits the
;;; same *scratch* buffer.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(type "hello")
(press "C-x 2")
(press "C-x o")
(type "TWO")
(check-buffer "typed in other window" "helloTWO")
