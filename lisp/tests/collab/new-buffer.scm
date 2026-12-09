;;; C-x b can create and switch to a new buffer.

(set-buffer (find-buffer "*scratch*"))
(switch-to-buffer "new-file.scm")

(check "current buffer" "new-file.scm" (buffer-name (current-buffer)))
