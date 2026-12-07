;;; command-loop.scm --- the one event-driven loop; next-event is the only
;;; blocking primitive.

(define (command-loop)
  ;; A restarted loop (after `C-g` aborted a command) must not inherit a
  ;; half-open minibuffer.
  (%set-minibuffer! #f "" "")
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
