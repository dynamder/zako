;;; IGNORED: Steel 0.8.3 upstream env slot panic; re-check after upgrading.
;;; BUG: redefining a builtin whose initializer references that builtin inside
;;; `with-handler` corrupts Steel's environment table (index out of bounds).

(bug-start "06-define-with-handler")
(define quotient (with-handler (lambda (e) 0) (quotient 7 2)))
(check "redefinition survives" 3 quotient)
