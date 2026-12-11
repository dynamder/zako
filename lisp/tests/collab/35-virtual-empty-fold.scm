;;; A pure fold is found through the cursor region, so delete works on it.


(let ((buffer (%buffer-create "case35")))
  (%buffer-insert! buffer 0 "abc")
  (%set-buffer-modified! buffer #f)
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (let ((fold (%virtual-replace buffer 1 2 "" "fold" #f #t)))
    (check "folded display" "ac" (%buffer-text buffer))
    (%set-point-region! buffer 1 fold)
    (check "region is the fold" fold (%point-region buffer))
    (delete-virtual-region)
    (check "display after delete" "abc" (%buffer-text buffer))
    (check "span removed" 0 (%virtual-count buffer))))
