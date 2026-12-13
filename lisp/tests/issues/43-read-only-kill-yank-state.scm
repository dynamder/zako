;;; Regression for #43: failed kills and yanks on a read-only buffer must not
;;; mutate the kill ring or the mark.

(let ((buffer (get-buffer-create "issue-43-target")))
  (set-buffer buffer)
  (insert "hello world")
  (kill-new "KEEP")
  (set-buffer-read-only! buffer #t)
  (goto-char 6)
  (check "mark starts unset" #f (mark))
  (check "kill-line reports read-only"
         "buffer is read-only"
         (string-downcase
          (with-handler (lambda (error) (value->string error))
                        (kill-line)
                        (current-message))))
  (check "failed kill leaves the ring unchanged" (list "KEEP") (kill-ring))
  (check "yank reports read-only"
         "buffer is read-only"
         (string-downcase
          (with-handler (lambda (error) (value->string error))
                        (yank)
                        (current-message))))
  (check "failed yank leaves the mark unset" #f (mark))
  (check-buffer "failed edits leave the text unchanged" "hello world")
  (kill-buffer-object buffer))
