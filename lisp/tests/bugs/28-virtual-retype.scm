;;; BUG: after one virtual insert the Scheme insert wrapper re-selects Real at
;;; the span end, so the next typed character falls into the source.

(bug-start "28-virtual-retype")
(let ((buffer (%buffer-create "bug28")))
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
