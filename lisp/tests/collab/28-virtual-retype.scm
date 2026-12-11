;;; Consecutive self-inserts inside an editable Insert span keep growing the
;;; span and never touch the source.


(let ((buffer (%buffer-create "case28")))
  (%buffer-insert! buffer 0 "abcd")
  (%set-buffer-modified! buffer #f)
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (let ((span (%virtual-insert buffer 2 "XY" "" #t #t)))
    (%set-point-region! buffer 3 span)
    (self-insert "Q")
    (self-insert "Z")
    (check "display text" "abXQZYcd" (%buffer-text buffer))
    (check "source text" "abcd" (%source-text buffer))
    (check "modified" #f (%buffer-modified? buffer))))
