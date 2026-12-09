;;; C-g cancels find-file and leaves point in the current buffer.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(%queue-key! "d")
(%queue-key! "o")
(%queue-key! "e")
(%queue-key! "s")
(%queue-key! "C-g")
(press "C-x C-f")
(check-echo "cancelled" "Quit")
(type "after")
(check-buffer "typing continues" "after")
