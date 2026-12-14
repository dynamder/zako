;;; Regression for #61: a backreference past the last capturing group is an
;;; invalid replacement, not an empty string.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abc abc")
(goto-char 0)
(check "out-of-range backreference is rejected"
       'rejected
       (with-handler (lambda (error) 'rejected)
                     (query-replace-all 'regexp "a" "\\9")))
(check-buffer "rejected replacement leaves the buffer unchanged" "abc abc")

(delete-region 0 (point-max))
(insert "foobar")
(goto-char 0)
(check "context-sensitive groups keep the full region"
       (vector "foo" "foo")
       (%buffer-regexp-groups (current-buffer) 0 3 "(foo)\\B" #t))
(check "context-sensitive replacement count" 1
       (query-replace-all 'regexp "(foo)\\B" "X\\1"))
(check-buffer "context-sensitive replacement text" "Xfoobar")

(delete-region 0 (point-max))
(insert "a")
(goto-char 0)
(check "absent optional group expands empty" 1
       (query-replace-all 'regexp "(a)(b)?" "\\1[\\2]"))
(check-buffer "absent optional group result" "a[]")
