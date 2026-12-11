;;; BUG: virtualize-region adjacent to an empty Replace returns an error but
;;; nevertheless reorders the hidden source text (abc -> acb) with modified #f.

(bug-start "31-virtual-author-atomic")
(let ((buffer (%buffer-create "bug31")))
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
