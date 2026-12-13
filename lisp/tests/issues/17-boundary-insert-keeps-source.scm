;;; Regression for #17: an insert at an editable span boundary must not overlap
;;; the next span or corrupt the saved source.

(let ((buffer (get-buffer-create "issue-17-overlap")))
  (set-buffer buffer)
  (insert "abcd")
  (goto-char 1)
  (let* ((first (virtual-insert buffer 1 "X" "" #t #t))
         (second (virtual-insert buffer 2 "Y" "" #t #t)))
    (check "two adjacent editable spans" "aXYbcd" (buffer-text buffer))
    (let ((outcome (with-handler (lambda (error) 'rejected)
                                 (%insert-region! buffer 2 "Q" first))))
      (check "boundary insert is rejected and keeps the source"
             (list 'rejected "abcd")
             (list (if (eq? outcome 'rejected) 'rejected 'accepted)
                   (source-text buffer))))
    (check "the neighbouring span keeps its range"
           (vector 2 3)
           (virtual-range buffer second)))
  (kill-buffer-object buffer))
