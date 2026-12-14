;;; eval-raw.scm --- replace the captured raw eval primitives with guarded ones.

(define %raw-eval-string #f)
(define %raw-load #f)

(define (install-raw-eval-guards!)
  (let ((raw-eval %raw-eval-string-primitive)
        (raw-load %raw-load-primitive))
    (set! %raw-eval-string
          (lambda (source)
            (%ensure-eval-depth source)
            (raw-eval source)))
    (set! %raw-load
          (lambda (path)
            (%ensure-file-depth path)
            (raw-load path)))
    (set! %raw-eval-string-primitive %raw-eval-string)
    (set! %raw-load-primitive %raw-load)))

(install-raw-eval-guards!)
