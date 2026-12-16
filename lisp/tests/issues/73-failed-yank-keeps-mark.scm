;;; Regression for #73: a failed yank leaves the mark unchanged.

(test-start "failed-yank-keeps-mark")

(let ((buffer (get-buffer-create "issue-73-target")))
  (kill-new "payload")
  (set-buffer buffer)
  (insert "abc")
  (set-buffer-read-only! buffer #t)
  (goto-char 1)
  (check "mark starts unset" #f (mark))
  (check "yank reports read-only"
         "Buffer is read-only"
         (with-handler (lambda (error) (value->string error)) (yank)))
  (check "failed yank leaves mark unset" #f (mark))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "issue-73-preexisting-mark")))
  (kill-new "payload")
  (set-buffer buffer)
  (insert "abcdef")
  (let ((id (virtual-replace buffer 1 3 "…" "fold" #f #t)))
    (set-point-region! buffer 1 id)
    (%set-buffer-mark! buffer 4)
    (check "preexisting mark starts at 4" 4 (mark))
    (check "yank fails on a read-only virtual span"
           'failed
           (with-handler (lambda (error) 'failed) (yank)))
    (check "failed yank keeps the preexisting mark" 4 (mark))
    (check "failed yank leaves point and text unchanged" (list 1 "a…def")
           (list (point) (buffer-text buffer)))
    (kill-buffer-object buffer)))

(let ((buffer (get-buffer-create "issue-73-yank-pop")))
  (kill-new "old")
  (kill-new "new")
  (set-buffer buffer)
  (insert "ab")
  (goto-char 1)
  (handle-key "C-y")
  (check-buffer "yank before read-only pop" "anewb")
  (let ((mark-before (mark)))
    (set-buffer-read-only! buffer #t)
    (handle-key "M-y")
    (check "yank-pop reports read-only"
           "Error: Buffer is read-only"
           (current-message))
    (check "failed yank-pop keeps the mark" mark-before (mark))
    (check-buffer "failed yank-pop keeps the buffer" "anewb"))
  (kill-buffer-object buffer))
