;;; G2: running a named command moves point, and editing continues afterwards.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(run-command 'move-end-of-buffer)
(insert "Z")

(check-buffer "typed after command" "Z")
