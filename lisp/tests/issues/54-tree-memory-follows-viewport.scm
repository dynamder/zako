;;; Regression for #54: syntax trees retain ~80x the text instead of tracking the viewport
;;; 500000 chars is the largest buffer the language layer still parses on refresh
;;; (MAX_HIGHLIGHT_CHARS); scaled down from the issue's 20 MB case.

(define (repeat-text text count)
  (if (= count 0)
      ""
      (let ((half (repeat-text text (quotient count 2))))
        (if (even? count)
            (string-append half half)
            (string-append text half half)))))

(define buffer (get-buffer-create "issue-54-large.scm"))
(set-buffer buffer)
(insert (repeat-text "(define (f x) (+ x 1))\n"
                     (string->number (%getenv "ZAKO_ISSUE54_FORMS"))))
(insert "abc")
(scm-mode)
(%tree-node-kind buffer 0)
(display "PARSED\n")
(%sleep-ms 2500)
