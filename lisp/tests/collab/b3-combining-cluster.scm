;;; B3: a combining cluster is one grapheme for editing.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "e\u{301}")
(check-buffer "combining text" "e\u{301}")
(delete-backward-char)
(check-buffer "backspace removes cluster" "")
