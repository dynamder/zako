;;; IGNORED: Steel 0.8.3 panics with an out-of-bounds env slot when a builtin is redefined inside `with-handler`; re-check after upgrading.
;;; The test asserts that the redefinition returns normally instead of crashing.

(define quotient (with-handler (lambda (e) 0) (quotient 7 2)))
(check "redefinition survives" 3 quotient)
