;;; Regression for #20: a failed undo must not leave its group on the redo
;;; stack, where redo would apply the edits a second time.

(test-start "failed-undo-replays-on-redo")

(let ((buffer (get-buffer-create "issue-20-target")))
  (set-buffer buffer)
  (insert "abcd")
  (undo-boundary)
  (goto-char 2)
  (insert "XY")
  (check-buffer "paste text" "abXYcd")
  (virtual-replace buffer 2 4 "XY" "virtual" #t #t)
  (check-buffer "virtualized text" "abXYcd")
  (with-handler (lambda (error) #f) (%buffer-undo! buffer))
  (with-handler (lambda (error) #f) (%buffer-redo! buffer))
  (check-buffer "failed undo plus redo keeps one paste" "abXYcd")
  (check "the source keeps one paste" "abXYcd" (source-text buffer))
  (kill-buffer-object buffer))
