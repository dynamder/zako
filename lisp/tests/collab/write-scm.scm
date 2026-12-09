;;; E6: writing a new buffer to a .scm path switches it to Scheme mode.

(set-buffer (get-buffer-create "plain-new-buffer"))
(write-file "target/headless-new-buffer.scm")

(check "mode after write" "Scheme" (%buffer-mode-name (current-buffer)))
(check "name after write" "headless-new-buffer.scm" (buffer-name (current-buffer)))
