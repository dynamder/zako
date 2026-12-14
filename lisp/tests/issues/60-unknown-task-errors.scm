;;; IGNORED: run by crates/zako/tests/issues_native.rs.
;;; Regression for #60: %task-take-result silently returns #() for unknown tasks

(test-start "unknown-task-errors")

(define (error-text thunk)
  (with-handler (lambda (error) (value->string error)) (thunk) ""))

(check "task-take-result reports no such task"
       "no such task: 999"
       (error-text (lambda () (%task-take-result 999))))
(check "task-await reports no such task"
       "no such task: 999"
       (error-text (lambda () (%task-await 999))))
(check "task-cancel reports no such task"
       "no such task: 999"
       (error-text (lambda () (%task-cancel 999))))

(define slow (%task-spawn-sleep 5000))
(check "a running task still yields #() from task-take-result"
       0
       (vector-length (%task-take-result slow)))
(check "a live task can still be cancelled"
       #t
       (with-handler (lambda (error) #f)
                     (%task-cancel slow)
                     #t))
