;;; Builtin eval and reader entrypoints share the source depth guard.

(require-builtin steel/base)

(define deep (string-append (make-string 100000 #\') "1"))

(define (depth-error? thunk)
  (with-handler
    (lambda (error)
      (string-prefix? "Error: Generic: source nests 100000 levels deep"
                      (value->string error)))
    (thunk)
    #f))

(check "eval-string depth guard" #t (depth-error? (lambda () (eval-string deep))))
(check "eval! depth guard" #t (depth-error? (lambda () (eval! deep))))
(check "read! depth guard" #t (depth-error? (lambda () (read! deep))))
(check "read depth guard" #t (depth-error? (lambda () (read (open-input-string deep)))))
(check "shallow eval-string" 3 (eval-string "(+ 1 2)"))
