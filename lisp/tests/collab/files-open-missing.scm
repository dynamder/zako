;;; E8: visiting a missing path creates an empty visiting buffer with the
;;; auto-detected mode, and says so in the echo area.

(set-buffer (find-buffer "*scratch*"))
(find-file "target/session-missing.scm")

(check "missing buffer name" "session-missing.scm" (buffer-name (current-buffer)))
(check-buffer "missing buffer empty" "")
(check "missing mode" "Scheme" (%buffer-mode-name (current-buffer)))
(check-echo "opened message" "Opened session-missing.scm")
