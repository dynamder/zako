;;; Author commands act on the cursor region, not just on span-at-point.


(let ((buffer (%buffer-create "case34")))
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
