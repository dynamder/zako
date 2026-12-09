;;; E9b: a modified buffer is only killed through the explicit force path.

(let ((buffer (get-buffer-create "session-kill-protected.txt")))
  (set-buffer buffer)
  (insert "dirty")
  (check "refused" #f (kill-buffer "session-kill-protected.txt"))
  (check "kept" "dirty" (buffer-text buffer))
  (check "echo" "Buffer session-kill-protected.txt modified; kill anyway?"
         (current-message))
  (check "forced" #t (kill-buffer-force "session-kill-protected.txt"))
  (check "gone" #f (find-buffer "session-kill-protected.txt")))

(let ((buffer (get-buffer-create "session-kill-clean.txt")))
  (set-buffer buffer)
  (check "clean killed" #t (kill-buffer "session-kill-clean.txt"))
  (check "clean gone" #f (find-buffer "session-kill-clean.txt")))
