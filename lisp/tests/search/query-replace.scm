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

;; A whole interactive query-replace session shares one undo group.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "foo foo foo")
(goto-char 0)

(define *script-events* (box '()))
(define (install-scripted-events! keys)
  (set-box! *script-events*
            (map (lambda (key) (vector "key" key "press")) keys))
  (set! %next-event
        (lambda ()
          (let ((events (unbox *script-events*)))
            (if (null? events)
                (vector "quit")
                (begin
                  (set-box! *script-events* (cdr events))
                  (car events)))))))
(install-scripted-events!
 '("f" "o" "o" "Enter" "x" "Enter" "y" "y" "q"))
(run-command 'query-replace)
(check-buffer "session replaced two matches" "x x foo")
(check "one undo reverts the whole session" #t
       (%buffer-undo! (current-buffer)))
(check-buffer "session undone in one step" "foo foo foo")
