;;; Editing a backward regexp isearch from "^" to "^^" keeps the zero-width
;;; match at the search origin active instead of reporting failure.

(test-start "isearch-backward-zero-width-edit")

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abc")
(goto-char 0)

(let* ((start (isearch-initial-state 'regexp 'backward 0))
       (first (isearch-transition start "^"))
       (edited (isearch-transition first "^")))
  (check "backward first zero-width match" (vector 0 0) (isearch-state-match first))
  (check "backward edited zero-width match" (vector 0 0) (isearch-state-match edited))
  (check "backward edited zero-width is not failing"
         #f
         (isearch-state-failing edited))
  (check "backward edited zero-width is wrapped"
         #t
         (isearch-state-wrapped edited))
  (check "backward edited zero-width stays active" 'active (isearch-state-status edited)))
