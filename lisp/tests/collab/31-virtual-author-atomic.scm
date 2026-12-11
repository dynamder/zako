;;; A failed virtualize-region does not reorder hidden source text.


(let ((buffer (%buffer-create "case31")))
  (%buffer-insert! buffer 0 "abc")
  (%set-buffer-modified! buffer #f)
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (%virtual-replace buffer 1 2 "" "fold" #f #t)
  (%set-buffer-point! buffer 1)
  (%set-buffer-mark! buffer 1)
  (%set-buffer-point! buffer 2)
  (with-handler (lambda (error) #f) (virtualize-region))
  (check "display" "ac" (%buffer-text buffer))
  (check "source" "abc" (%source-text buffer))
  (check "modified" #f (%buffer-modified? buffer)))
