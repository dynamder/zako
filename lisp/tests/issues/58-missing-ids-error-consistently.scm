;;; Regression for #58: Missing window/span/task ids behave inconsistently

(test-start "missing-ids-error-consistently")

(define buffer (%buffer-create "issue-58-ids"))
(%buffer-set-text! buffer "abc")

(check "an unknown window errors in recenter"
       #t
       (with-handler (lambda (error) #t)
                     (%window-recenter! 12345)
                     #f))
(check "an unknown window errors in scroll"
       #t
       (with-handler (lambda (error) #t)
                     (%scroll-window! 12345 1)
                     #f))
(check "an unknown window errors in window-buffer"
       #t
       (with-handler (lambda (error) #t)
                     (%window-buffer 12345)
                     #f))
(check "an unknown span errors in virtual-text"
       #t
       (with-handler (lambda (error) #t)
                     (%virtual-text buffer 12345)
                     #f))
(check "an unknown task errors in task-take-result"
       #t
       (with-handler (lambda (error) #t)
                     (%task-take-result 12345)
                     #f))
