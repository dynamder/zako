;;; Typing at a read-only span boundary is rejected without touching the
;;; source.


(let ((buffer (%buffer-create "case41")))
  (%buffer-insert! buffer 0 "abcd")
  (%set-buffer-modified! buffer #f)
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (let ((span (%virtual-insert buffer 2 "XY" "" #f #t)))
    (%set-point-region! buffer 2 span)
    (self-insert "Q")
    (check "display text" "abXYcd" (%buffer-text buffer))
    (check "source text" "abcd" (%source-text buffer))
    (check "modified" #f (%buffer-modified? buffer))))
