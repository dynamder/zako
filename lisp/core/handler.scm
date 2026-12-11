;;; handler.scm --- a VM-safe replacement for Steel's `with-handler`.
;;;
;;; Steel 0.8.3 implements `with-handler` with reset/shift. Re-raising from a
;;; handler therefore aborts the VM ("Failed to find an open continuation").
;;; This version builds on `call-with-exception-handler` and contains errors
;;; raised by the handler itself, so a handler that re-raises cannot kill the
;;; owner thread.

(define-syntax with-handler
  (syntax-rules ()
    [(_ h b ...)
     (call-with-exception-handler
       (lambda (err)
         (call-with-exception-handler
           (lambda (inner) (if #f #f))
           (lambda () (h err))))
       (lambda () b ...))]))
