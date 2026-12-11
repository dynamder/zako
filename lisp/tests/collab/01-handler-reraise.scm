;;; BUG: re-raising inside a `with-handler` handler kills the VM instead of
;;; propagating a normal Scheme error.

(test-start "01-handler-reraise")
(with-handler (lambda (e) (error (value->string e))) (error "boom"))
(check "handler survives" #t #t)
