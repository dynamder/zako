;;; BUG: yank-pop accepts a yank session that is still positionally valid after
;;; an unrelated command. Emacs only allows yank-pop right after a yank.

(test-start "17-yank-pop-last-command")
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
