;;; D2: undo merges consecutive self-inserts; redo restores them.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(insert "abc")
(undo)
(check-line "undo" 1 "")

(run-command 'redo)
(check-line "redo" 1 "abc")
