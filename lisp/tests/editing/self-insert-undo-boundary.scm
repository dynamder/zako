;;; self-insert starts its own undo group instead of merging into the previous
;;; command.

(test-start "self-insert-undo-boundary")
(set-buffer (get-buffer-create "*bug18*"))
(insert "abc")
(run-command 'newline)
(handle-key "d")
(handle-key "e")
(run-command 'undo)
(check-buffer "self-insert starts its own undo group" "abc\n")
