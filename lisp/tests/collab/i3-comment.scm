;;; I3: M-; comments the line and toggles it back.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(insert "x")
(comment-dwim)
(check-line "commented" 1 "; x")

(comment-dwim)
(check-line "uncommented" 1 "x")
