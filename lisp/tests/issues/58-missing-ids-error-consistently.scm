;;; IGNORED: run by crates/zako/tests/issues_native.rs.
;;; Regression for #58: Missing window/span/task ids behave inconsistently

(test-start "missing-ids-error-consistently")

(define (error-text thunk)
  (with-handler (lambda (error) (value->string error)) (thunk) ""))

(define buffer (%buffer-create "issue-58-ids"))
(%buffer-set-text! buffer "abc")

(check "an unknown window reports its raw id in recenter"
       "no such window: 12345"
       (error-text (lambda () (%window-recenter! 12345))))
(check "an unknown window reports its raw id in scroll"
       "no such window: 12345"
       (error-text (lambda () (%scroll-window! 12345 1))))
(check "an unknown window reports its raw id in window-buffer"
       "no such window: 12345"
       (error-text (lambda () (%window-buffer 12345))))
(check "an unknown window reports its raw id in window-modeline"
       "no such window: 12345"
       (error-text (lambda () (%window-modeline 12345))))
(check "an unknown window reports its raw id in set-window-modeline"
       "no such window: 12345"
       (error-text (lambda () (%set-window-modeline! 12345 "x"))))

(check "an unknown span errors in virtual-text"
       "virtual content: no such virtual span: 12345"
       (error-text (lambda () (%virtual-text buffer 12345))))
(check "an unknown span reports the same text when removing"
       "virtual content: no such virtual span: 12345"
       (error-text (lambda () (%virtual-remove buffer 12345))))
(check "an unknown task errors in task-take-result"
       "no such task: 12345"
       (error-text (lambda () (%task-take-result 12345))))
(check "an unknown task errors in task-await"
       "no such task: 12345"
       (error-text (lambda () (%task-await 12345))))
(check "an unknown task errors in task-cancel"
       "no such task: 12345"
       (error-text (lambda () (%task-cancel 12345))))
