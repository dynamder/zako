;;; `yank-pop` only accepts a yank session from the immediately preceding
;;; command.

(test-start "yank-pop-command-boundary")
(set-buffer (get-buffer-create "*bug17*"))
(delete-region 0 (point-max))
(kill-new "OLD")
(kill-new "NEW")
(goto-char 0)
(run-command 'yank)
(run-command 'set-mark-command)
(run-command 'yank-pop)
(check-buffer "rejected yank-pop leaves the yank in place" "NEW")
(check "yank-pop after an unrelated command is rejected"
       #t
       (string-contains? (current-message) "not a yank"))
