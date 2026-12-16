;;; Regression for #62: case preservation must not capitalize a lowercase
;;; replacement for the multi-character uppercase mapping of the sharp s.

(test-start "sharp-s-case-preservation")

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "ß")
(goto-char 0)
(check "sharp s replacement count" 1 (query-replace-all 'literal "ß" "ss"))
(check-buffer "sharp s replacement text" "ss")
