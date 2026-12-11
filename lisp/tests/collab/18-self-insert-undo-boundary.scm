;;; BUG: self-insert bypasses the command loop's undo boundary, so typed
;;; characters are merged into the preceding command's undo group.

(test-start "18-self-insert-undo-boundary")
(set-buffer (get-buffer-create "*bug18*"))
(insert "abc")
(run-command 'newline)
(handle-key "d")
(handle-key "e")
(run-command 'undo)
(check-buffer "self-insert starts its own undo group" "abc\n")
