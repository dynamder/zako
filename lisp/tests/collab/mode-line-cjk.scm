;;; F5: a CJK file name keeps the mode-line readable and aligned.

(let ((buffer (get-buffer-create "中文文件.scm")))
  (set-buffer buffer)
  (scm-mode)
  (%session-focus-buffer! buffer)
  (refresh-modelines)
  (check-mode-line "cjk mode line" " 中文文件.scm  Scheme  L1:1  -")
  (check-frame-row "cjk mode line row" 23 " 中文文件.scm  Scheme  L1:1  -"))
