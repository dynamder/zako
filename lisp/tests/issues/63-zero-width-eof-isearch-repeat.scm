;;; Regression for #63: repeating a zero-width regexp match at EOF must report
;;; failure instead of wrapping back to the same position forever.

(test-start "zero-width-eof-isearch-repeat")

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abc")
(goto-char 3)
(let* ((start (isearch-initial-state 'regexp 'forward 3))
       (first (isearch-transition start "$"))
       (second (isearch-transition first "C-s")))
  (check "first zero-width match is at eof" (vector 3 3) (isearch-state-match first))
  (check "repeat does not wrap to the same eof match"
         #f
         (and (isearch-state-wrapped second)
              (equal? (isearch-state-match second) (vector 3 3))))
  (check "repeat reports failure" #t (isearch-state-failing second)))
