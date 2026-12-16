;;; Regression for #54: syntax trees retain ~80x the text instead of tracking the viewport
;;; 500000 chars is the largest buffer the language layer still parses on refresh
;;; (MAX_HIGHLIGHT_CHARS); scaled down from the issue's 20 MB case.
;;; %tree-node-kind exercises the bounded point-query window. Whole-buffer
;;; consumers such as check-parens parse a transient full tree, whose peak is
;;; proportional to the buffer and outside this viewport memory bound.

(define (repeat-text text count)
  (if (= count 0)
      ""
      (let ((half (repeat-text text (quotient count 2))))
        (if (even? count)
            (string-append half half)
            (string-append text half half)))))

;; The memory test scales the buffer through the env var; the generic behavior
;; suite runs the script as-is, so fall back to the small baseline.
(define forms (or (string->number (%getenv "ZAKO_ISSUE54_FORMS")) 1000))

(define buffer (get-buffer-create "issue-54-large.scm"))
(set-buffer buffer)
(insert (repeat-text "(define (f x) (+ x 1))\n" forms))
(insert "abc")
(scm-mode)
(%tree-node-kind buffer 0)
(display "PARSED\n")
(%sleep-ms 2500)
