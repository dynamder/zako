;;; Regression for #34: undo after deleting next to a zero-width Replace span
;;; must restore the original source, not a reordered projection.

(test-start "zero-width-replace-undo-source")

(let ((buffer (get-buffer-create "issue-34-target")))
  (set-buffer buffer)
  (insert "abcd")
  (virtual-replace buffer 1 3 "" "" #f #f)
  (undo-boundary)
  (goto-char 1)
  (check "delete forward removes the visible tail" #t (%buffer-delete-forward! buffer))
  (check "undo restores the display" #t (%buffer-undo! buffer))
  (check "display after undo" "ad" (buffer-text buffer))
  (check "source after undo" "abcd" (source-text buffer))
  (kill-buffer-object buffer))
