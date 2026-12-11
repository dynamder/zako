;;; BUG: creating many buffers with the same base name is O(n^3) because every
;;; candidate name is checked with a full scan of the buffer table.

(test-start "19-buffer-name-quadratic")
(define baseline (length (buffer-names)))
(define start (%now-ms))
(define created '())
(let loop ((index 0))
  (if (< index 1500)
      (begin
        (set! created (cons (get-buffer-create "same") created))
        (loop (+ index 1)))
      #t))
(define elapsed (- (%now-ms) start))
(define (all-unique? items)
  (or (null? items)
      (and (not (member (car items) (cdr items)))
           (all-unique? (cdr items)))))
(check "creating 1500 same-named buffers is fast" #t (< elapsed 3000))
(check "all created buffers exist" (+ baseline 1500) (length (buffer-names)))
(check "created buffer names are unique" #t (all-unique? (map buffer-name created)))
(let loop ((buffers created))
  (if (null? buffers)
      #t
      (begin
        (kill-buffer-object (car buffers))
        (loop (cdr buffers)))))
