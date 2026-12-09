;;; G4: submitting an empty minibuffer cancels the command.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(%queue-key! "Enter")
(press "C-x C-f")
(check-echo "find-file cancelled" "Cancelled")

(%queue-key! "Enter")
(press "C-x b")
(check-echo "switch-buffer cancelled" "Cancelled")

(%queue-key! "Enter")
(press "C-x k")
(check-echo "kill-buffer cancelled" "Cancelled")

(%queue-key! "Enter")
(press "M-x")
(check-echo "mx quit" "Quit")
