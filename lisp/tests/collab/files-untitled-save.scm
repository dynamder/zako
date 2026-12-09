;;; E6: saving a buffer without a file asks the caller for a path; writing it
;;; associates the buffer and switches it to the auto-detected mode.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "new-content")

(check "save needs a path" #f (save-current-buffer))
(write-file "target/collab-untitled.scm")

(check "saved file name"
       (expand-file-name "target/collab-untitled.scm")
       (%buffer-file-name (current-buffer)))
(check "saved mode" "Scheme" (%buffer-mode-name (current-buffer)))
(check "saved bytes" "new-content" (file-text "target/collab-untitled.scm"))
