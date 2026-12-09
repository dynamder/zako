;;; E10: a failing save reports in the echo area and leaves the buffer intact.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abc")

(with-handler
  (lambda (error)
    (error-message (string-append "Error: " (value->string error))))
  (write-file "target"))

(check-echo-prefix "write error" "Error:")
(check-line "buffer intact" 1 "abc")
(check "modified remains" #t (buffer-modified? (current-buffer)))
