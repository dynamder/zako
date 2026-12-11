;;; Editing flips the modified flag, saving writes and clears it, and the
;;; saved bytes are readable through the editor again.

(let ((buffer (get-buffer-create "session-save.txt")))
  (set-buffer buffer)
  (set-buffer-file-name! buffer "target/integration-session-save.txt")
  (delete-region 0 (point-max))
  (insert "hello")
  (check-buffer "edited" "hello")
  (check "modified" #t (buffer-modified? buffer))
  (save-current-buffer)
  (check "unmodified after save" #f (buffer-modified? buffer))
  (check "saved bytes" "hello" (file-text "target/integration-session-save.txt"))
  (kill-buffer-object buffer))
