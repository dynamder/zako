;;; D3: C-k kills to end of line, or the newline when point is already at EOL.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abc\ndef")
(goto-char 1)

(kill-line)
(check-buffer "kill to eol" "a\ndef")
(yank)
(check-buffer "yank" "abc\ndef")
(end-of-line)
(kill-line)
(check-buffer "kill newline" "abcdef")
