;;; Regression for #43: failed kills and yanks on a read-only buffer must not
;;; mutate the kill ring or the mark.

(test-start "read-only-kill-yank-state")

(let ((buffer (get-buffer-create "issue-43-target")))
  (set-buffer buffer)
  (insert "hello world")
  (kill-new "KEEP")
  (let ((ring-before (kill-ring)))
    (set-buffer-read-only! buffer #t)
    (goto-char 6)
    (check "mark starts unset" #f (mark))
    (check "kill-line reports read-only"
           "Buffer is read-only"
           (with-handler (lambda (error) (value->string error))
                         (kill-line)
                         (current-message)))
    (check "failed kill leaves the ring unchanged" ring-before (kill-ring))
    (check "yank reports read-only"
           "Buffer is read-only"
           (with-handler (lambda (error) (value->string error))
                         (yank)
                         (current-message)))
    (check "failed yank leaves the mark unset" #f (mark))
    (check-buffer "failed edits leave the text unchanged" "hello world")
    (kill-buffer-object buffer)))

(let ((buffer (get-buffer-create "issue-43-locked")))
  (set-buffer buffer)
  (insert "hello world")
  (kill-new "KEEP")
  (let ((ring-before (kill-ring)))
    (set-buffer-edit-mode! buffer 'locked)
    (goto-char 6)
    (check "locked kill-line reports locked"
           "Buffer is locked"
           (with-handler (lambda (error) (value->string error))
                         (kill-line)
                         (current-message)))
    (check "locked failed kill leaves the ring unchanged" ring-before (kill-ring))
    (check "locked yank reports locked"
           "Buffer is locked"
           (with-handler (lambda (error) (value->string error))
                         (yank)
                         (current-message)))
    (check "locked failed yank leaves the mark unset" #f (mark))
    (check-buffer "locked failed edits leave the text unchanged" "hello world")
    (kill-buffer-object buffer)))

(let ((buffer (get-buffer-create "issue-43-noop-messages")))
  (set-buffer buffer)
  (insert "abc")
  (set-buffer-read-only! buffer #t)
  (goto-char (point-max))
  (check "kill-line keeps its end-of-buffer message"
         "End of buffer"
         (with-handler (lambda (error) (value->string error)) (kill-line)))
  (check "kill-word keeps its end-of-buffer message"
         "End of buffer"
         (with-handler (lambda (error) (value->string error)) (kill-word)))
  (goto-char 0)
  (check "backward-kill-word keeps its beginning-of-buffer message"
         "Beginning of buffer"
         (with-handler (lambda (error) (value->string error))
                       (backward-kill-word)))
  (check "kill-region keeps its no-mark message"
         "No mark set"
         (with-handler (lambda (error) (value->string error)) (kill-region)))
  (check-buffer "no-op kill commands leave the text unchanged" "abc")
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "issue-43-empty-kill-region")))
  (set-buffer buffer)
  (insert "hello world")
  (goto-char 4)
  (set-mark-command)
  (kill-region)
  (check "empty kill-region reports nothing to kill"
         "Nothing to kill"
         (current-message))
  (check "empty kill-region clears the mark" #f (mark))
  (check-buffer "empty kill-region leaves the text unchanged" "hello world")
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "issue-43-empty-kill-region-read-only")))
  (set-buffer buffer)
  (insert "hello world")
  (kill-new "KEEP")
  (set-buffer-read-only! buffer #t)
  (goto-char 4)
  (set-mark-command)
  (let ((ring-before (kill-ring)))
    (check "read-only empty kill-region reports read-only"
           "Buffer is read-only"
           (with-handler (lambda (error) (value->string error))
                         (kill-region)
                         (current-message)))
    (check "read-only empty kill-region keeps the mark" 4 (mark))
    (check "read-only empty kill-region keeps the ring" ring-before (kill-ring))
    (check-buffer "read-only empty kill-region keeps the text" "hello world"))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "issue-43-empty-kill-region-locked")))
  (set-buffer buffer)
  (insert "hello world")
  (kill-new "KEEP")
  (set-buffer-edit-mode! buffer 'locked)
  (goto-char 4)
  (set-mark-command)
  (let ((ring-before (kill-ring)))
    (check "locked empty kill-region reports locked"
           "Buffer is locked"
           (with-handler (lambda (error) (value->string error))
                         (kill-region)
                         (current-message)))
    (check "locked empty kill-region keeps the mark" 4 (mark))
    (check "locked empty kill-region keeps the ring" ring-before (kill-ring))
    (check-buffer "locked empty kill-region keeps the text" "hello world"))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "issue-43-backward-kill")))
  (set-buffer buffer)
  (insert "hello world")
  (kill-new "KEEP")
  (let ((ring-before (kill-ring)))
    (set-buffer-read-only! buffer #t)
    (goto-char (point-max))
    (check "backward-kill-word reports read-only"
           "Buffer is read-only"
           (with-handler (lambda (error) (value->string error))
                         (backward-kill-word)
                         (current-message)))
    (check "failed backward-kill-word leaves the ring unchanged" ring-before (kill-ring))
    (check "failed backward-kill-word leaves point unchanged" 11 (point))
    (check-buffer "failed backward-kill-word leaves the text unchanged" "hello world")
    (kill-buffer-object buffer)))

(let ((buffer (get-buffer-create "issue-43-virtual-kill")))
  (set-buffer buffer)
  (insert "abcdef")
  (kill-new "KEEP")
  (let ((ring-before (kill-ring))
        (id (virtual-replace buffer 1 3 "…" "fold" #f #t)))
    (set-point-region! buffer 1 id)
    (check "kill-line fails on a read-only virtual span"
           'failed
           (with-handler (lambda (error) 'failed) (kill-line)))
    (check "failed virtual kill leaves the ring unchanged" ring-before (kill-ring))
    (check-buffer "failed virtual kill leaves the text unchanged" "a…def")
    (kill-buffer-object buffer)))
