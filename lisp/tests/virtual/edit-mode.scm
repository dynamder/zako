;;; Buffer edit modes: read-only allows virtual display edits; locked forbids
;;; both source and virtual mutations.

(let ((buffer (get-buffer-create "virtual-edit-mode-test")))
  (set-buffer buffer)
  (insert "abc")
  (set-buffer-read-only! buffer #t)
  (check "read-only mode" (quote read-only) (buffer-edit-mode buffer))

  (let ((id (virtual-insert buffer 1 "XY" "virtual" #t #t)))
    (check "read-only virtual insert" "aXYbc" (buffer-text buffer))
    (check "read-only source unchanged" "abc" (source-text buffer))
    (set-buffer-edit-mode! buffer 'locked)
    (check "locked virtual insert" "buffer is locked"
           (with-handler
             (lambda (error) (value->string error))
             (virtual-insert buffer 0 "Q" "virtual" #t #t)))
    (set-buffer-edit-mode! buffer 'read-only)
    (virtual-remove buffer id)
    (check "virtual remove clears display" "abc" (buffer-text buffer)))

  (let ((id (virtual-replace buffer 0 3 "HI" "virtual" #t #t)))
    (set-point-region! buffer 1 id)
    (check "read-only realize is blocked" "HI" (buffer-text buffer))
    (realize-virtual-region)
    (check "realize keeps virtual text" "HI" (buffer-text buffer))
    (check "realize keeps source" "abc" (source-text buffer))
    (check-echo "realize message" "Buffer is read-only"))

  (kill-buffer-object buffer))
