;;; Literal replacement preserves word-initial capitalization when the matched
;;; text starts with a non-letter character.

(test-start "query-replace-case-prefix")

(set-buffer (find-buffer "*scratch*"))

(check "case action parenthesized" 'capitalize (query-replace-case-action "foo" "(Foo)"))
(check "case action leading space" 'capitalize (query-replace-case-action "foo" " Foo"))
(check "case action leading digit" 'capitalize (query-replace-case-action "foo" "1Foo"))
(check "case action plain" 'capitalize (query-replace-case-action "foo" "Foo"))
(check "case action sharp s" #f (query-replace-case-action "ß" "ß"))

(delete-region 0 (point-max))
(insert "(Foo)")
(goto-char 0)
(check "parenthesized replacement count" 1 (query-replace-all 'literal "(foo)" "bar baz"))
(check-buffer "parenthesized replacement keeps initials" "Bar Baz")

(delete-region 0 (point-max))
(insert " Foo Bar")
(goto-char 0)
(check "leading space replacement count" 1 (query-replace-all 'literal " foo" "bar baz"))
(check-buffer "leading space replacement keeps initials" "Bar Baz Bar")

(delete-region 0 (point-max))
(insert "1Foo Bar")
(goto-char 0)
(check "leading digit replacement count" 1 (query-replace-all 'literal "1foo" "bar baz"))
(check-buffer "leading digit replacement keeps initials" "Bar Baz Bar")
