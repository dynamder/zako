;;; eval.scm --- evaluate forms and guard dynamic compilation depth.
;;;
;;; Steel's `Expr::from_value` rejects improper lists, so `(eval (read ...))`
;;; cannot evaluate an alist. Compiling `value->string` through `eval-string`
;;; handles dotted pairs, while self-evaluating values are returned as-is
;;; because their printed form loses the literal syntax (a string would become
;;; a symbol).

(define (eval-string source)
  (%raw-eval-string source))

(define load
  (let ((enter %load-path-enter!)
        (leave %load-path-leave!)
        (raw-load %raw-load))
    (lambda (path)
      (let ((full (enter path)))
        (dynamic-wind
          (lambda () #t)
          (lambda () (raw-load full))
          (lambda () (leave)))))))

(define (eval form)
  (cond
    ((string? form) form)
    ((char? form) form)
    ((number? form) form)
    ((boolean? form) form)
    (else
      (%ensure-value-depth form)
      (eval-string (value->string form)))))
