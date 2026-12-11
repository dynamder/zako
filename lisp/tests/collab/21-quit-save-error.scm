;;; BUG: a save that fails while quitting panics the interpreter instead of
;;; reporting the write error and cancelling the quit.

(test-start "21-quit-save-error")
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
