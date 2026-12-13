;;; Regression for #27: editing large Scheme files reparses the tree on every keystroke

(define (repeat-text text count)
  (if (= count 0)
      ""
      (let ((half (repeat-text text (quotient count 2))))
        (if (even? count)
            (string-append half half)
            (string-append text half half)))))

(let ((buffer (get-buffer-create "issue-27-large.scm")))
  (set-buffer buffer)
  (insert (repeat-text "(define (f x) (+ x 1))\n" 40000))
  (scm-mode)
  (goto-char 500000)
  (define edits 10)
  (define start (%now-ms))
  (let loop ((index 0))
    (if (< index edits)
        (begin
          (handle-key "x")
          (loop (+ index 1)))
        #t))
  (define elapsed (- (%now-ms) start))
  (display (string-append "ELAPSED " (number->string elapsed) " ms\n"))
  (check "10 self-inserts in a 900 KB buffer stay under 100 ms"
         #t
         (< elapsed (* edits 10)))
  (kill-buffer-object buffer))
