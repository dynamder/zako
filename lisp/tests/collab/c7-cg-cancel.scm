;;; C7: C-g cancels M-x and leaves the buffer alone.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(%queue-key! "v")
(%queue-key! "i")
(%queue-key! "C-g")
(press "M-x")
(check-echo "quit" "Quit")
(check-buffer "buffer untouched" "")
