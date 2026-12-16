;;; eval-raw.scm --- replace the captured raw eval primitives with guarded ones.

(define %raw-eval-string #f)
(define %raw-load #f)
(define %guarded-eval-bang #f)
(define %guarded-read-bang #f)
(define %guarded-read #f)
(define %guarded-read-syntax-object #f)
(define %guarded-run-bang #f)
(define %guarded-expand-bang #f)
(define %guarded-emit-expanded #f)
(define %guarded-load-expanded #f)
(define %guarded-engine-add-module #f)
(define %guarded-expand-syntax #f)
(define %guarded-engine-new #f)

(define (install-raw-eval-guards!)
  (let ((raw-eval-string %raw-eval-string-primitive)
        (raw-load %raw-load-primitive)
        (raw-read-bang %raw-read-bang-primitive)
        (raw-run-bang %raw-run-bang-primitive)
        (raw-expand-bang %raw-expand-bang-primitive)
        (raw-emit-expanded %raw-emit-expanded-primitive)
        (raw-load-expanded %raw-load-expanded-primitive)
        (raw-engine-add-module %raw-engine-add-module-primitive)
        (raw-expand-syntax %raw-expand-syntax-primitive))
    (set! %raw-eval-string
          (lambda (source)
            (%ensure-eval-depth source)
            (raw-eval-string source)))
    (set! %raw-load
          (lambda (path)
            (%ensure-file-depth path)
            (raw-load path)))
    (set! %guarded-eval-bang
          (lambda (source)
            (%ensure-eval-depth source)
            (error "eval! is disabled: fresh engines do not install depth guards")))
    (set! %guarded-read-bang
          (lambda (source)
            (%ensure-eval-depth source)
            (raw-read-bang source)))
    (set! %guarded-read
          (lambda args
            (%read-port-datum (if (null? args) (current-input-port) (car args)))))
    (set! %guarded-read-syntax-object
          (lambda args
            (%read-port-syntax-object (if (null? args) (current-input-port) (car args)))))
    (set! %guarded-run-bang
          (lambda (engine expression)
            (if (string? expression)
                (%ensure-eval-depth expression)
                (begin
                  (%ensure-value-depth expression)
                  (for-each
                    (lambda (part)
                      (%ensure-eval-depth (%value->string part)))
                    expression)))
            (raw-run-bang engine expression)))
    (set! %guarded-expand-bang
          (lambda (expressions)
            (%ensure-value-depth expressions)
            (for-each
              (lambda (expression)
                (%ensure-eval-depth (%value->string expression)))
              expressions)
            (raw-expand-bang expressions)))
    (set! %guarded-emit-expanded
          (lambda (path)
            (%ensure-file-depth path)
            (raw-emit-expanded path)))
    (set! %guarded-load-expanded
          (lambda (path)
            (%ensure-file-depth path)
            (raw-load-expanded path)))
    (set! %guarded-engine-add-module
          (lambda (engine path)
            (%ensure-file-depth path)
            (raw-engine-add-module engine path)))
    (set! %guarded-expand-syntax
          (lambda (value)
            (%ensure-value-depth value)
            (%ensure-eval-depth (%value->string value))
            (raw-expand-syntax value)))
    (set! %guarded-engine-new
          (lambda args
            (error "Engine::new is disabled: fresh engines do not install depth guards")))
    (set! %raw-eval-string-primitive %raw-eval-string)
    (set! %raw-load-primitive %raw-load)
    (set! %raw-eval-bang-primitive %guarded-eval-bang)
    (set! %raw-read-bang-primitive %guarded-read-bang)
    (set! %raw-read-primitive %guarded-read)
    (set! %raw-read-syntax-object-primitive %guarded-read-syntax-object)
    (set! %raw-run-bang-primitive %guarded-run-bang)
    (set! %raw-expand-bang-primitive %guarded-expand-bang)
    (set! %raw-emit-expanded-primitive %guarded-emit-expanded)
    (set! %raw-load-expanded-primitive %guarded-load-expanded)
    (set! %raw-engine-add-module-primitive %guarded-engine-add-module)
    (set! %raw-expand-syntax-primitive %guarded-expand-syntax)))

(install-raw-eval-guards!)
