;;; B4: Backspace removes one whole ZWJ family, not a code point.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(paste "👨‍👩‍👧‍👦")
(check-buffer "zwj text" "👨‍👩‍👧‍👦")
(press "Backspace")
(check-buffer "backspace removes family" "")
