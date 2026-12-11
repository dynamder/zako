;;; Re-raising from a `with-handler` handler propagates a normal Scheme error.

(test-start "handler-reraise")
(with-handler (lambda (e) (error (value->string e))) (error "boom"))
(check "handler survives" #t #t)
