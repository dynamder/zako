;;; C3: a terminal paste is inserted as one event, keeps line breaks, and undo
;;; removes the whole paste in one step.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(paste "第一行\n第二行")
(check-buffer "paste cjk" "第一行\n第二行")
(check-line "first line" 1 "第一行")
(check-line "second line" 2 "第二行")
(press "C-x u")
(check-buffer "undo paste" "")
