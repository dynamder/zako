;;; eval.scm --- evaluate forms and guard dynamic compilation depth.
;;;
;;; Steel's `Expr::from_value` rejects improper lists, so `(eval (read ...))`
;;; cannot evaluate an alist. Compiling `value->string` through `eval-string`
;;; handles dotted pairs, while self-evaluating values are returned as-is
;;; because their printed form loses the literal syntax (a string would become
;;; a symbol).

(define (eval-string source)
  (%ensure-eval-depth source)
  (%raw-eval-string source))

(define (load path)
  (%ensure-file-depth path)
  (%raw-load path))

(define (eval form)
  (cond
    ((string? form) form)
    ((char? form) form)
    ((number? form) form)
    ((boolean? form) form)
    (else (eval-string (value->string form)))))
