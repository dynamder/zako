;;; BUG: tree-sitter navigation primitives receive display positions but parse
;;; the source projection. With a hint at the front, forward-node moves into
;;; the current form instead of past it.

(bug-start "36-virtual-tree-coordinates")
(let ((buffer (%buffer-create "bug36")))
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
