;;; BUG: a Real match that starts right after two adjacent virtual spans is
;;; rejected, so searching for the real text just after the spans fails.

(bug-start "33-virtual-search-adjacent")
(let ((buffer (%buffer-create "bug33")))
  (%buffer-insert! buffer 0 "ABCDab")
  (%set-buffer-modified! buffer #f)
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (%virtual-replace buffer 0 2 "AB" "" #f #t)
  (%virtual-replace buffer 2 4 "CD" "" #f #t)
  (%set-buffer-point! buffer 0)
  (check "real search finds text after the spans" (vector 4 6)
         (search-forward "ab")))
