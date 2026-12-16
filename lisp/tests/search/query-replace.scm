;;; query-replace case rules, regexp expansion and replace-all.

(test-start "query-replace")

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(check "case all caps" 'upcase (query-replace-case-action "foo" "FOO"))
(check "case capitalized" 'capitalize (query-replace-case-action "foo" "Foo"))
(check "case lower" #f (query-replace-case-action "foo" "foo"))
(check "case mixed" #f (query-replace-case-action "foo" "fOo"))
(check "case from upper" #f (query-replace-case-action "Foo" "Foo"))

(check "upcase initials"
       "Bar Baz BAr 123"
       (query-replace-upcase-initials "bar baz bAr 123"))

(check "expand backrefs"
       "1a"
       (query-replace-expand-regexp "\\2\\1" (vector "a1" "a" "1") "a1"))
(check "expand whole"
       "<a1>"
       (query-replace-expand-regexp "<\\&>" (vector "a1" "a" "1") "a1"))
(check "expand missing group"
       'caught
       (with-handler
         (lambda (error) 'caught)
         (query-replace-expand-regexp "\\9" (vector "a1" "a" "1") "a1")))
(check "expand backslash"
       "\\"
       (query-replace-expand-regexp "\\\\" (vector) ""))
(check "expand question"
       "?"
       (query-replace-expand-regexp "\\?" (vector) ""))
(check "invalid escape"
       'caught
       (with-handler
         (lambda (error) 'caught)
         (query-replace-expand-regexp "\\q" (vector) "")))
(check "trailing escape"
       'caught
       (with-handler
         (lambda (error) 'caught)
         (query-replace-expand-regexp "x\\" (vector) "")))

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "foo FOO Foo fOo")
(goto-char 0)
(check "literal all" 4 (query-replace-all 'literal "foo" "bar"))
(check "literal case result" "bar BAR Bar bar" (buffer-text (current-buffer)))

(delete-region 0 (point-max))
(insert "a1 b2")
(goto-char 0)
(check "regexp groups"
       (vector "a1" "a" "1")
       (%buffer-regexp-groups (current-buffer) 0 2 "([a-z])([0-9])" #t))
(check "regexp all" 2 (query-replace-all 'regexp "([a-z])([0-9])" "\\2\\1"))
(check "regexp result" "1a 2b" (buffer-text (current-buffer)))

(delete-region 0 (point-max))
(insert "Foo")
(goto-char 0)
(check "literal from upper exact" 1 (query-replace-all 'literal "Foo" "bar"))
(check "literal from upper result" "bar" (buffer-text (current-buffer)))

(delete-region 0 (point-max))
(insert "Foo")
(goto-char 0)
(check "regexp no case transfer" 1 (query-replace-all 'regexp "[A-Za-z]+" "bar"))
(check "regexp no case result" "bar" (buffer-text (current-buffer)))

(delete-region 0 (point-max))
(insert "a")
(goto-char 0)
(check "invalid regexp replace"
       'caught
       (with-handler
         (lambda (error) 'caught)
         (query-replace-all 'regexp "(" "x")))

(check "M-% binding" 'query-replace (lookup-key-exact "M-%"))
(check "C-M-% binding" 'query-replace-regexp (lookup-key-exact "C-M-%"))
