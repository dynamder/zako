;;; Regression for #47: undo then redo must keep an Insert span anchored where
;;; it was, instead of moving it past the surrounding text.

(test-start "insert-span-anchor-after-redo")

(let ((buffer (get-buffer-create "issue-47-target")))
  (set-buffer buffer)
  (insert "abcd")
  (undo-boundary)
  (goto-char 2)
  (let ((span (virtual-insert buffer 2 "XY" "virtual" #t #t)))
    (set-point-region! buffer 3 span)
    (insert "Q")
    (check-buffer "virtual edit text" "abXQYcd")
    (check "undo virtual edit" #t (%buffer-undo! buffer))
    (check "undo source insertion" #t (%buffer-undo! buffer))
    (check "redo source insertion" #t (%buffer-redo! buffer))
    (check-buffer "redo restores the hint position" "abXYcd")
    (check "redo restores the span anchor" (vector 2 4) (virtual-range buffer span)))
  (kill-buffer-object buffer))
