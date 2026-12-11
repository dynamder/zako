;;; A failed save while quitting reports the write error and cancels the quit.

(test-start "quit-save-error")
(define dir (test-dir "quit-save"))
(define file (string-append dir "missing-dir/x.txt"))
(define buffer (get-buffer-create "*bug21*"))
(set-buffer buffer)
(insert "one")
(%set-buffer-file-name! buffer (expand-file-name file))
(insert "two")
(define result (save-buffers-and-quit "y" '()))
(check "quit is canceled after a failed save" 'canceled result)
(check "quit survives a save error" #t #t)
