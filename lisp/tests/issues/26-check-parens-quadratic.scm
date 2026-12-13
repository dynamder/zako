;;; Regression for #26: tree position conversion is O(n^2), so check-parens takes seconds on ~1 MB

(define (repeat-text text count)
  (if (= count 0)
      ""
      (let ((half (repeat-text text (quotient count 2))))
        (if (even? count)
            (string-append half half)
            (string-append text half half)))))

(let ((buffer (get-buffer-create "issue-26-large.scm")))
  (set-buffer buffer)
  (insert (repeat-text "(define (f x) (+ x 1))\n" 34782))
  (scm-mode)
  (goto-char 0)
  (define start (%now-ms))
  (check-parens)
  (define elapsed (- (%now-ms) start))
  (check "balanced ~800 KB source" "Parens balance" (current-message))
  (display (string-append "ELAPSED " (number->string elapsed) " ms\n"))
  (check "check-parens on ~800 KB stays under 2 s" #t (< elapsed 2000))
  (kill-buffer-object buffer))
