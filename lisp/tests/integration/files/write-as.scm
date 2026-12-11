;;; Writing to a new path renames the buffer and auto-selects scm-mode.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "saved-as")

(write-file "target/integration-write-as.scm")

(check "write-as file name"
       (expand-file-name "target/integration-write-as.scm")
       (%buffer-file-name (current-buffer)))
(check "write-as mode" "Scheme" (%buffer-mode-name (current-buffer)))
(check "write-as bytes" "saved-as" (file-text "target/integration-write-as.scm"))
