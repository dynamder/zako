;;; D1: a fundamental-mode buffer has no indent function, so Tab inserts a tab.

(let ((buffer (get-buffer-create "*fundamental*")))
  (set-buffer buffer)
  (delete-region 0 (point-max))
  (fundamental-mode)
  (insert "abc")
  (indent-for-tab-command)
  (check-buffer "tab inserted" "abc\t")
  (check "fundamental mode" "Fundamental" (%buffer-mode-name (current-buffer)))
  (kill-buffer-object buffer))
