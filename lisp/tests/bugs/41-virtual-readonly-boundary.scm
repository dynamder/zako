;;; BUG: at a read-only virtual span's boundary the insert path chooses Real,
;;; so typing bypasses the read-only policy and writes the real source.

(bug-start "41-virtual-readonly-boundary")
(let ((buffer (%buffer-create "bug41")))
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
