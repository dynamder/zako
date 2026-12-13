;;; Regression for #60: %task-take-result silently returns #() for unknown tasks

(test-start "unknown-task-errors")

(define (error-text thunk)
  (with-handler (lambda (error) (value->string error)) (thunk) ""))

(check "task-take-result reports no such task"
       #t
       (string-contains? (error-text (lambda () (%task-take-result 999)))
                         "no such task"))
(check "task-await reports no such task"
       #t
       (string-contains? (error-text (lambda () (%task-await 999)))
                         "no such task"))
