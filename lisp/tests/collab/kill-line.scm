;;; D3: C-k kills to end of line, or the newline when point is already at EOL.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abc\ndef")
(goto-char 1)

(press "C-k")
(check-buffer "kill to eol" "a\ndef")
(press "C-y")
(check-buffer "yank" "abc\ndef")
(press "C-e")
(press "C-k")
(check-buffer "kill newline" "abcdef")
