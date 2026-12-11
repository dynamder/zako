;;; BUG: a provider cannot insert a span at the display gap of an empty
;;; Replace, although adjacent spans are documented as allowed.

(bug-start "40-virtual-provider-adjacent-empty")
(let ((buffer (%buffer-create "bug40")))
  (%buffer-insert! buffer 0 "abc")
  (%set-buffer-modified! buffer #f)
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (%virtual-replace buffer 1 2 "" "fold" #f #t)
  (check "provider insert succeeds" #t
         (with-handler (lambda (error) #f)
                       (%virtual-insert buffer 1 "H" "" #f #t)
                       #t))
  (check "display text" "aHc" (%buffer-text buffer))
  (check "source text" "abc" (%source-text buffer))
  (check "span count" 2 (%virtual-count buffer)))
