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
(check "shallow eval!" #t
       (with-handler (lambda (error) #f) (eval! "(+ 1 2)") #t))

(define nested-deep
  (string-append (make-string 50000 #\() "1" (make-string 50000 #\))))

(check "read depth guard on nested forms" #t
       (with-handler
         (lambda (error)
           (string-prefix? "Error: Generic: source nests 50000 levels deep"
                           (value->string error)))
         (read (open-input-string nested-deep))
         #f))

(define tail-port (open-input-string (string-append "(a) " nested-deep)))
(check "shallow read ignores a later deep form" '(a) (read tail-port))
(check "deep form after shallow read is rejected" #t
       (with-handler
         (lambda (error)
           (string-prefix? "Error: Generic: source nests 50000 levels deep"
                           (value->string error)))
         (read tail-port)
         #f))

(check "read keeps ports independent" #t
       (let* ((p1 (open-input-string "(a) (b)"))
              (p2 (open-input-string "(c)"))
              (a (read p1))
              (b (read p2))
              (eof (read p2)))
         (and (equal? a '(a))
              (equal? b '(c))
              (eof-object? eof))))

(check "sequential reads share one port" #t
       (let* ((port (open-input-string "42 43"))
              (first (read port))
              (second (read port)))
         (and (= first 42) (= second 43) (eof-object? (read port)))))

(check "load path primitives are hidden" #f
       (or (procedure? %load-path-enter!) (procedure? %load-path-leave!)))
(check "async dispatch primitives are hidden" #f
       (or (procedure? %async-scope-enter!)
           (procedure? %async-scope-leave!)
           (procedure? %end-async-event!)))
