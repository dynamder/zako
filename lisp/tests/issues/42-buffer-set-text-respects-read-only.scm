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

(define writable (%buffer-create "issue-42-writable"))
(%buffer-set-text! writable "base")
(let ((span (%virtual-insert writable 1 "XY" "" #t #t)))
  (%set-point-region! writable 2 span)
  (%buffer-insert! writable 0 "Z")
  (%set-buffer-modified! writable #t)
  (check "edit is modified before reload" #t (%buffer-modified? writable))
  (%buffer-set-text! writable "fresh")
  (check "successful reload replaces text" "fresh" (%buffer-text writable))
  (check "successful reload clears modified" #f (%buffer-modified? writable))
  (check "successful reload clears spans" 0 (vector-length (%virtual-spans writable)))
  (check "successful reload resets region" #f (%point-region writable))
  (check "successful reload resets point" 0 (%buffer-point writable))
  (check "successful reload clears undo" #f (%buffer-undo! writable))
  (check "successful reload clears redo" #f (%buffer-redo! writable)))
