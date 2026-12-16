;;; Regression for #19: undo must accept valid multi-edit groups, including a
;;; bulk replacement and a yank cycle whose final text is shorter.

(test-start "multi-edit-undo-group")

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "foo foo foo")
(goto-char 0)
(check "bulk replacement count" 3 (query-replace-all 'literal "foo" "X"))
(check-buffer "bulk replacement text" "X X X")
(check "one undo removes the bulk replacement"
       #t
       (with-handler (lambda (error) (list 'error (value->string error)))
                     (%buffer-undo! (current-buffer))))
(check-buffer "bulk replacement undone" "foo foo foo")

(delete-region 0 (point-max))
(kill-new "x")
(kill-new "long")
(handle-key "C-y")
(handle-key "M-y")
(check-buffer "yank-pop keeps only the older entry" "x")
(check "one undo removes the yank cycle"
       #t
       (with-handler (lambda (error) (list 'error (value->string error)))
                     (%buffer-undo! (current-buffer))))
(check-buffer "yank cycle undone" "")
