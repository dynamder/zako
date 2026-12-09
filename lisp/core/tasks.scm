;;; tasks.scm --- background task notifications and introspection.
;;;
;;; Scheme owns only task ids. Rust stores the results; `%task-await` is the
;;; blocking variant (it leaves keyboard input queued, like Emacs
;;; `accept-process-output`), `%task-take-result` serves fire-and-forget tasks.

(require "util.scm")
(require "messages.scm")
(require "events.scm")

(define (task-entry id)
  (let loop ((rows (vector->list (%task-list))))
    (cond
      ((null? rows) #f)
      ((= (vector-ref (car rows) 0) id) (car rows))
      (else (loop (cdr rows))))))

;; Awaited tasks are already removed by the time this runs, so it is a no-op
;; for them. Unawaited tasks stay in the table (and in StateDoc) until someone
;; takes the result.
(on-async 'zako-task/done
  (lambda (id)
    (let ((entry (task-entry (string->number id))))
      (if entry
          (message (string-append "Task " (vector-ref entry 1) ": " (vector-ref entry 2)))))))

(define (task-list)
  (vector->list (%task-list)))

(provide task-list)
