;;; BUG: on the last line without a trailing newline, grapheme boundaries are
;;; computed per code point; the ZWJ family emoji must stay one grapheme.

(test-start "13-grapheme-boundary-eol")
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
