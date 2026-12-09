;;; D3: M-w copies the region and C-y inserts the copied text at point.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(type "abc def")
(press "C-a")
(press "C-@")
(press "M-f")
(press "M-w")
(check-echo "saved region" "Saved region")
(press "M->")
(press "C-y")
(check-buffer "yank copied region" "abc defabc")
