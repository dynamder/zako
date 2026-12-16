;;; Private eval context stays out of listings, name lookup and shared windows.

(test-start "private-context-hidden")
(define context (current-buffer))
(define context-name (buffer-name context))
(insert "secret")

(check "starts in a client context" #t (string-prefix? " *client-" context-name))
(check "context is not listed" #f (member context-name (buffer-names)))
(check "context cannot be found by name" #f (find-buffer context-name))
(check "context stays current" context (current-buffer))
(check "context still accepts edits" "secret" (buffer-text context))
