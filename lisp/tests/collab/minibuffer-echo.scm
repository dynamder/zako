;;; G3: M-x with an unknown name reports in the echo area and keeps the buffer.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(%queue-key! "z")
(%queue-key! "z")
(%queue-key! "z")
(%queue-key! "Enter")
(press "M-x")
(check-echo "unknown command" "No command: zzz")
(check-buffer "buffer untouched" "")
