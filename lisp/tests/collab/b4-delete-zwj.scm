;;; B4: Backspace removes one whole ZWJ family, not a code point.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "👨‍👩‍👧‍👦")
(check-buffer "zwj text" "👨‍👩‍👧‍👦")
(delete-backward-char)
(check-buffer "backspace removes family" "")
