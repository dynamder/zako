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

(define (install-raw-eval-guards!)
  (let ((raw-eval-string %raw-eval-string-primitive)
        (raw-load %raw-load-primitive)
        (raw-eval-bang %raw-eval-bang-primitive)
        (raw-read-bang %raw-read-bang-primitive)
        (raw-read %raw-read-primitive)
        (raw-read-syntax-object %raw-read-syntax-object-primitive)
        (raw-run-bang %raw-run-bang-primitive)
        (raw-expand-bang %raw-expand-bang-primitive)
        (raw-emit-expanded %raw-emit-expanded-primitive)
        (raw-load-expanded %raw-load-expanded-primitive)
        (raw-engine-add-module %raw-engine-add-module-primitive))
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
            (raw-eval-bang source)))
    (set! %guarded-read-bang
          (lambda (source)
            (%ensure-eval-depth source)
            (raw-read-bang source)))
    (set! %guarded-read
          (lambda args
            (let* ((text (if (null? args)
                             (read-port-to-string)
                             (read-port-to-string (car args)))))
              (%ensure-eval-depth text)
              (raw-read (open-input-string text)))))
    (set! %guarded-read-syntax-object
          (lambda args
            (let* ((text (if (null? args)
                             (read-port-to-string)
                             (read-port-to-string (car args)))))
              (%ensure-eval-depth text)
              (raw-read-syntax-object (open-input-string text)))))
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
    (set! %raw-engine-add-module-primitive %guarded-engine-add-module)))

(install-raw-eval-guards!)
