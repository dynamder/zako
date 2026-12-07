;;; command-loop.scm --- the one event-driven loop; next-event is the only
;;; blocking primitive.

(define (command-loop)
  (set! *key-prefix* '())
  (let loop ()
    (let ((event (%next-event)))
      (handle-event event)
      (cond
        (*running*
         (run-hooks 'post-command-hook)
         (%redisplay)
         (loop))
        (else #f)))))
