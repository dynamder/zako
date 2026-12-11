;;; BUG: next-virtual-region cannot detect an empty Replace as the current
;;; span, so it jumps back to the same fold instead of moving on.

(bug-start "39-virtual-empty-fold-nav")
(let ((buffer (%buffer-create "bug39")))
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
