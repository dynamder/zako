;;; A ZWJ family stays one grapheme on the last line without a trailing newline.

(test-start "grapheme-boundary-eol")
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "a👨‍👩‍👧‍👦")
(define b (current-buffer))
(check "family is one grapheme" 8 (%buffer-next-boundary b 1))
(goto-char 1)
(forward-char)
(check "forward-char crosses the family" 8 (point))
(goto-char 1)
(delete-char)
(check-buffer "delete-char removes the family" "a")
