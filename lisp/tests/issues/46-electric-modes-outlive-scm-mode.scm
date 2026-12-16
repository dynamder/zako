;;; Regression for #46: electric-pair/electric-indent stay on after leaving scm-mode

(test-start "electric-modes-outlive-scm-mode")

(let ((buffer (get-buffer-create "issue-46-text.txt")))
  (set-buffer buffer)
  (scm-mode)
  (check "scm-mode enables electric-pair-mode" #t (minor-mode-enabled? 'electric-pair-mode))
  (check "scm-mode enables electric-indent-mode" #t (minor-mode-enabled? 'electric-indent-mode))
  (set-major-mode! 'text-mode "Text")
  (check "electric-pair-mode turns off with the major mode"
         #f
         (minor-mode-enabled? 'electric-pair-mode))
  (check "electric-indent-mode turns off with the major mode"
         #f
         (minor-mode-enabled? 'electric-indent-mode))
  (handle-key "(")
  (check "typing in text-mode inserts one character" "(" (buffer-text buffer))
  (kill-buffer-object buffer))
