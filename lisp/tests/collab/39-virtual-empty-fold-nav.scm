;;; next-virtual-region moves past a pure fold when the cursor region is the
;;; fold.


(let ((buffer (%buffer-create "case39")))
  (%buffer-insert! buffer 0 "abc")
  (%set-buffer-modified! buffer #f)
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (let ((fold (%virtual-replace buffer 1 2 "" "fold" #f #t)))
    (let ((next (%virtual-insert buffer 2 "H" "" #f #t)))
      (%set-point-region! buffer 1 fold)
      (next-virtual-region)
      (check "next span point" 2 (point))
      (check "next span region" next (point-region buffer)))))
