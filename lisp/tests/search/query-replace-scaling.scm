;;; `query-replace-all` replaces 50000 matches in bounded time.

(test-start "query-replace-scaling")
(set-buffer (get-buffer-create "*bug20*"))
(insert (make-string 50000 #\a))
(goto-char 0)
(define start (%now-ms))
(define count (query-replace-all 'literal "a" "b"))
(define elapsed (- (%now-ms) start))
(check "every occurrence was replaced" 50000 count)
(check "replacement preserved the length" 50000 (buffer-size (current-buffer)))
(check "query-replace-all is not quadratic" #t (< elapsed 8000))
