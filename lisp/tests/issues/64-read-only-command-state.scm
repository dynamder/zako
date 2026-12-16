;;; Regression for #64: read-only buffers must report the protection for
;;; comment/indent/yank instead of a false success or a moved mark.

(test-start "read-only-command-state")

(let ((buffer (get-buffer-create "issue-64-comment")))
  (set-buffer buffer)
  (insert "(foo)\n(bar)\n")
  (set-buffer-read-only! buffer #t)
  (goto-char 0)
  (check "comment-dwim reports the protection"
         "Buffer is read-only"
         (with-handler (lambda (error) (value->string error))
                       (comment-dwim)
                       (current-message)))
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
         "Buffer is read-only"
         (with-handler (lambda (error) (value->string error))
                       (indent-region)
                       (current-message)))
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
         "Buffer is read-only"
         (with-handler (lambda (error) (value->string error))
                       (yank)
                       (current-message)))
  (check "failed yank leaves the mark unset" #f (mark))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "issue-64-locked")))
  (set-buffer buffer)
  (insert "(foo)\n")
  (set-buffer-edit-mode! buffer 'locked)
  (goto-char 0)
  (check "indent-region without a region keeps its message"
         "No region"
         (with-handler (lambda (error) (value->string error))
                       (indent-region)))
  (check "comment-dwim reports locked"
         "Buffer is locked"
         (with-handler (lambda (error) (value->string error))
                       (comment-dwim)
                       (current-message)))
  (set-mark-command)
  (goto-char (point-max))
  (check "indent-region reports locked"
         "Buffer is locked"
         (with-handler (lambda (error) (value->string error))
                       (indent-region)
                       (current-message)))
  (check-buffer "locked commands leave the buffer alone" "(foo)\n")
  (kill-buffer-object buffer))
