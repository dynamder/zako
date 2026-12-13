;;; Regression for #73: a failed yank leaves the mark unchanged.

(let ((buffer (get-buffer-create "issue-73-target")))
  (kill-new "payload")
  (set-buffer buffer)
  (insert "abc")
  (set-buffer-read-only! buffer #t)
  (goto-char 1)
  (check "mark starts unset" #f (mark))
  (check "yank reports read-only"
         "buffer is read-only"
         (with-handler (lambda (error) (value->string error)) (yank)))
  (check "failed yank leaves mark unset" #f (mark))
  (kill-buffer-object buffer))
