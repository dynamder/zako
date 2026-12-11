;;; Typing at a virtual span boundary stays in the span instead of writing
;;; the real source.


(let ((buffer (%buffer-create "case27")))
  (%buffer-insert! buffer 0 "abcd")
  (%set-buffer-modified! buffer #f)
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (%set-buffer-point! buffer 1)
  (insert-virtual-text "ZZ")
  (self-insert "Q")
  (check "display text" "aZZQbcd" (%buffer-text buffer))
  (check "source text" "abcd" (%source-text buffer))
  (check "modified" #f (%buffer-modified? buffer)))
