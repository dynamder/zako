;;; Tree navigation converts display positions to source positions and maps
;;; its results back.


(let ((buffer (%buffer-create "case36")))
  (%buffer-insert! buffer 0 "(a) (b) (c)")
  (%set-buffer-modified! buffer #f)
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (scm-mode)
  (%virtual-insert buffer 0 "H" "" #f #f)
  (%set-buffer-point! buffer 1)
  (check "node range maps through the hint" (vector 1 4)
         (%tree-node-range buffer 1))
  (forward-node)
  (check "forward-node skips the first form" 4 (point)))
