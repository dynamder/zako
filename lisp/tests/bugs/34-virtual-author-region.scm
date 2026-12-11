;;; BUG: author commands ignore the cursor region. At the boundary shared by
;;; spans A and B, deleting while the region is A removes B instead.

(bug-start "34-virtual-author-region")
(let ((buffer (%buffer-create "bug34")))
  (%buffer-insert! buffer 0 "abXY")
  (%set-buffer-modified! buffer #f)
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (let ((a (%virtual-replace buffer 2 3 "A" "" #f #t))
        (b (%virtual-replace buffer 3 4 "B" "" #f #t)))
    (%set-point-region! buffer 3 a)
    (delete-virtual-region)
    (check "display after deleting region A" "abXB" (%buffer-text buffer))
    (check "one span remains" 1 (%virtual-count buffer))))
