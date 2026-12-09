;;; tasks.scm --- background task notifications and introspection.
;;;
;;; Scheme owns only task ids. Rust stores the results; `%task-await` is the
;;; blocking variant (it leaves keyboard input queued, like Emacs
;;; `accept-process-output`), `%task-take-result` serves fire-and-forget tasks.

(require "util.scm")
(require "messages.scm")
(require "events.scm")

;; Awaited tasks are already removed by the time this runs, so it is a no-op
;; for them. Unawaited tasks surface here.
(on-async 'zako-task/done
  (lambda (id)
    (let ((result (%task-take-result (string->number id))))
      (if (> (vector-length result) 0)
          (let ((kind (vector-ref result 0)))
            (message
              (if (> (vector-length result) 2)
                  (string-append "Task " kind ": " (value->string (vector-ref result 2)))
                  (string-append "Task " kind ": " (vector-ref result 1)))))))))

(define (task-list)
  (vector->list (%task-list)))

(provide task-list)
