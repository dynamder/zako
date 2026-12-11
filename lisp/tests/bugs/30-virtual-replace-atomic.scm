;;; BUG: %virtual-replace mutates the buffer before spans.add can reject the
;;; new span next to an empty Replace. The error path must leave state intact.

(bug-start "30-virtual-replace-atomic")
(let ((buffer (%buffer-create "bug30")))
  (%buffer-insert! buffer 0 "abc")
  (%set-buffer-modified! buffer #f)
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (let ((fold (%virtual-replace buffer 1 2 "" "fold" #f #t)))
    (check "initial display" "ac" (%buffer-text buffer))
    (check "initial source" "abc" (%source-text buffer))
    (check "replace errors" #t
           (with-handler (lambda (error) #t)
             (%virtual-replace buffer 0 1 "Q" "" #f #t)
             #f))
    (check "display after error" "ac" (%buffer-text buffer))
    (check "source after error" "abc" (%source-text buffer))
    (check "spans after error" 1 (%virtual-count buffer))
    (check "modified" #f (%buffer-modified? buffer))))
