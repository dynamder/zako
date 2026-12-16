;;; Regression for #45 follow-up: doc-quit fallback reuses the live scratch buffer

(test-start "doc-quit-reuses-scratch")

(set-buffer (find-buffer "*scratch*"))
(define original-scratch (current-buffer))
(let ((other (get-buffer-create "issue-45b-return")))
  (set-buffer other)
  (doc-open-manual)
  (kill-buffer-force "issue-45b-return")
  (doc-quit)
  (check "doc-quit returns to the existing scratch buffer"
         original-scratch
         (current-buffer)))
(check "doc-quit did not create a duplicate scratch buffer"
       1
       (length
        (filter (lambda (name) (string-prefix? "*scratch*" name))
                (buffer-names))))
