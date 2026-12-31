;;; %buffer-apply-edits! applies a display-space batch atomically.

(define (edit-error thunk)
  (with-handler (lambda (error) (value->string error)) (thunk)))

(let ((buffer (get-buffer-create "batch-edits")))
  (set-buffer buffer)
  (insert "abcdef")
  (undo-boundary)
  (check "batch edit returns true" #t
         (%buffer-apply-edits! buffer (list (vector 0 1 "A") (vector 2 3 "C"))))
  (check-buffer "batch edits applied" "AbCdef")
  (check "batch edit dirties buffer" #t (buffer-modified? buffer))
  (undo)
  (check-buffer "batch edit is one undo group" "abcdef")

  (check "overlapping edits rejected" #t
         (string? (edit-error
                    (lambda ()
                      (%buffer-apply-edits! buffer
                                            (list (vector 0 3 "x") (vector 2 4 "y")))))))
  (check-buffer "overlap leaves text unchanged" "abcdef")

  (check "out of bounds edit rejected" #t
         (string? (edit-error (lambda () (%buffer-apply-edits! buffer (list (vector 0 99 "x")))))))
  (check-buffer "out of bounds leaves text unchanged" "abcdef")

  (check "malformed edit rejected" #t
         (string? (edit-error (lambda () (%buffer-apply-edits! buffer (list (vector 0 1)))))))
  (check "invalid edit batch rejected" #t
         (string? (edit-error
                    (lambda ()
                      (%buffer-apply-edits! buffer
                                            (list (vector 0 1 "A") (vector 99 100 "Z")))))))
  (check-buffer "invalid batch leaves text unchanged" "abcdef")

  (let ((id (virtual-insert buffer 2 "XY" "virtual" #t #t)))
    (check-buffer "virtual insert display" "abXYcdef")
    (check "edit inside virtual rejected" #t
           (string? (edit-error (lambda () (%buffer-apply-edits! buffer (list (vector 3 4 "Q")))))))
    (check "edit covering virtual rejected" #t
           (string? (edit-error (lambda () (%buffer-apply-edits! buffer (list (vector 1 5 "Q")))))))
    (check "insertion inside virtual rejected" #t
           (string? (edit-error (lambda () (%buffer-apply-edits! buffer (list (vector 3 3 "Q")))))))
    (check "batch with virtual edit rejected atomically" #t
           (string? (edit-error
                      (lambda ()
                        (%buffer-apply-edits! buffer
                                              (list (vector 0 1 "A") (vector 3 4 "Q")))))))
    (check-buffer "virtual batch leaves display unchanged" "abXYcdef")
    (check "virtual batch leaves source unchanged" "abcdef" (source-text buffer))
    (virtual-remove buffer id))

  (set-buffer-read-only! buffer #t)
  (check "read-only batch rejected" #t
         (string? (edit-error (lambda () (%buffer-apply-edits! buffer (list (vector 0 1 "A")))))))
  (check-buffer "read-only leaves text unchanged" "abcdef")

  (kill-buffer-object buffer))
