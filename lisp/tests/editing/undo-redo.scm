;;; Undo merges consecutive self-inserts; redo restores them; undo works again.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(insert "abc")
(undo)
(check-line "undo" 1 "")

(run-command 'redo)
(check-line "redo" 1 "abc")

(undo)
(check-line "undo after redo" 1 "")

(insert "ab")
(undo-boundary)
(delete-region 0 1)
(check-line "delete" 1 "b")
(undo)
(check-line "undo delete" 1 "ab")
(run-command 'redo)
(check-line "redo delete" 1 "b")
(undo)
(check-line "undo delete after redo" 1 "ab")
