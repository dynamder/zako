;;; BUG: a zero-width regexp match at EOF with a non-empty replacement loops
;;; forever because the search position never advances past it.

(test-start "07-zero-width-eof-loop")
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abc")
(goto-char 0)
(check "zero-width eof replacement count" 1 (query-replace-all 'regexp "$" "x"))
(check-buffer "zero-width eof text" "abcx")
