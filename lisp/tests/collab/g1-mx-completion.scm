;;; G1: M-x completes a unique prefix without changing the input.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(check "unique completion" "undo" (minibuffer-complete "un" (command-names)))
