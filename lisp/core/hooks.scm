;;; hooks.scm --- simple symbol-keyed hook lists.

(require "util.scm")
(require "messages.scm")

(define *hooks* '())

(define (hook-functions name)
  (alist-get name *hooks* '()))

(define (add-hook name function)
  (set! *hooks* (alist-set name (cons function (hook-functions name)) *hooks*))
  name)

(define (remove-hook name function)
  (set! *hooks*
        (alist-set name
                   (filter (lambda (existing) (not (equal? existing function)))
                           (hook-functions name))
                   *hooks*))
  name)

(define (run-hooks name)
  (for-each
    (lambda (function)
      (with-handler
        (lambda (error) (error-message (string-append "Hook error: " (value->string error))))
        (function)))
    (hook-functions name)))

(provide hook-functions add-hook remove-hook run-hooks)
