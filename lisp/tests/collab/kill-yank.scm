;;; C-x kill and yank: C-w removes the region and C-y puts it back.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(type "hello")
(press "C-a")
(press "C-@")
(press "C-e")
(press "C-w")
(press "C-y")
(check-buffer "kill and yank" "hello")
