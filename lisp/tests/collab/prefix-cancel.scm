;;; C-g cancels a pending C-x prefix, and typing still works.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(press "C-x")
(press "C-g")
(check-echo "quit prefix" "Quit")

(type "ok")
(check-buffer "typing after cancel" "ok")
