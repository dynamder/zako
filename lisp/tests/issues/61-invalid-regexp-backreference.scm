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
