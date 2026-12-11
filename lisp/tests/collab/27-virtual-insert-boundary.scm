;;; BUG: `insert-virtual-content` leaves point at the span end, and the
;;; interactive insert path writes to the real source at a virtual-region
;;; boundary. Typing after C-c v i must keep the text virtual.

(bug-start "27-virtual-insert-boundary")
(let ((buffer (%buffer-create "bug27")))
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
