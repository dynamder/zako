;;; Regression for #64: read-only buffers must report the protection for
;;; comment/indent/yank instead of a false success or a moved mark.

(let ((buffer (get-buffer-create "issue-64-comment")))
  (set-buffer buffer)
  (insert "(foo)\n(bar)\n")
  (set-buffer-read-only! buffer #t)
  (goto-char 0)
  (check "comment-dwim reports the protection"
         "buffer is read-only"
         (string-downcase
          (with-handler (lambda (error) (value->string error))
                        (comment-dwim)
                        (current-message))))
  (check-buffer "comment-dwim leaves a read-only buffer alone" "(foo)\n(bar)\n")
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "issue-64-indent")))
  (set-buffer buffer)
  (insert "(foo)\n(bar)\n")
  (set-buffer-read-only! buffer #t)
  (goto-char 0)
  (set-mark-command)
  (goto-char (point-max))
  (check "indent-region reports the protection"
         "buffer is read-only"
         (string-downcase
          (with-handler (lambda (error) (value->string error))
                        (indent-region)
                        (current-message))))
  (check-buffer "indent-region leaves a read-only buffer alone" "(foo)\n(bar)\n")
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "issue-64-yank")))
  (set-buffer buffer)
  (insert "text")
  (kill-new "payload")
  (set-buffer-read-only! buffer #t)
  (goto-char 1)
  (check "mark starts unset" #f (mark))
  (check "yank reports read-only"
         "buffer is read-only"
         (string-downcase
          (with-handler (lambda (error) (value->string error))
                        (yank)
                        (current-message))))
  (check "failed yank leaves the mark unset" #f (mark))
  (kill-buffer-object buffer))
