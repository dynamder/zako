;;; Regression for #42: %buffer-set-text! bypasses read-only and clears modified/undo

(test-start "buffer-set-text-respects-read-only")

(define buffer (%buffer-create "issue-42-read-only"))
(%buffer-set-text! buffer "orig")
(%set-buffer-read-only! buffer #t)
(check "a read-only buffer rejects content replacement"
       #t
       (with-handler (lambda (error) #t)
                     (%buffer-set-text! buffer "hacked")
                     #f))
(check "the text is unchanged" "orig" (%buffer-text buffer))
(check "the modified flag stays false" #f (%buffer-modified? buffer))
