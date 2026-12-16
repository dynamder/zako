;;; Regression for #17: an insert at an editable span boundary shifts the next
;;; span and never changes the source projection.

(test-start "boundary-insert-keeps-source")

(let ((buffer (get-buffer-create "issue-17-overlap")))
  (set-buffer buffer)
  (insert "abcd")
  (goto-char 1)
  (let* ((first (virtual-insert buffer 1 "X" "" #t #t))
         (second (virtual-insert buffer 2 "Y" "" #t #t)))
    (check "two adjacent editable spans" "aXYbcd" (buffer-text buffer))
    (let ((outcome (with-handler (lambda (error) 'rejected)
                                 (%insert-region! buffer 2 "Q" first))))
      (check "boundary insert shifts the neighbour and keeps the source"
             (list "aXQYbcd" "abcd" (vector 3 4))
             (list (if (eq? outcome 'rejected) 'rejected (buffer-text buffer))
                   (source-text buffer)
                   (virtual-range buffer second))))
    (check "the inserted span grew"
           (vector 1 3)
           (virtual-range buffer first)))
  (kill-buffer-object buffer))
