;;; IGNORED: run by crates/zako/tests/issues_native.rs.
;;; Regression for #58: Missing window/span/task ids behave inconsistently

(test-start "missing-ids-error-consistently")

(define (error-text thunk)
  (with-handler (lambda (error) (value->string error)) (thunk) ""))

(define (every-error? expected thunks)
  (let loop ((rest thunks))
    (if (null? rest)
        #t
        (and (string=? expected (error-text (car rest)))
             (loop (cdr rest))))))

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

(check "a negative window id reports the raw id"
       #t
       (every-error?
        "no such window: -1"
        (list (lambda () (%window-buffer -1))
              (lambda () (%set-window-buffer! -1 buffer))
              (lambda () (%set-window-modeline! -1 "x"))
              (lambda () (%window-modeline -1))
              (lambda () (%window-start -1))
              (lambda () (%set-window-start! -1 0))
              (lambda () (%window-rect -1))
              (lambda () (%window-body-height -1))
              (lambda () (%window-visible-range -1))
              (lambda () (%window-width -1))
              (lambda () (%split-window -1 #t))
              (lambda () (%delete-window -1))
              (lambda () (%select-window! -1))
              (lambda () (%window-recenter! -1))
              (lambda () (%scroll-window! -1 1)))))
(check "a negative span id reports the raw id"
       "virtual span id out of range: -1"
       (error-text (lambda () (%virtual-text buffer -1))))
(check "a negative span id reports the raw id in remove"
       "virtual span id out of range: -1"
       (error-text (lambda () (%virtual-remove buffer -1))))
(check "a negative span id reports the raw id in policy"
       "virtual span id out of range: -1"
       (error-text (lambda () (%virtual-policy! buffer -1 #f #t))))
(check "a negative span id reports the raw id in range"
       "virtual span id out of range: -1"
       (error-text (lambda () (%virtual-range buffer -1))))

(check "an unknown span errors in region-substring"
       "virtual content: no such virtual span: 12345"
       (error-text (lambda () (%region-substring buffer 0 1 12345))))
(check "an unknown span errors in region-line-bounds"
       "virtual content: no such virtual span: 12345"
       (error-text (lambda () (%region-line-bounds buffer 0 12345))))
(check "an unknown span errors in region-end"
       "virtual content: no such virtual span: 12345"
       (error-text (lambda () (%region-end buffer 12345))))
(check "an unknown span errors in delete-region"
       "virtual content: no such virtual span: 12345"
       (error-text (lambda () (%delete-region! buffer 0 1 12345))))
(check "an unknown span errors in insert-region"
       "virtual content: no such virtual span: 12345"
       (error-text (lambda () (%insert-region! buffer 0 "Z" 12345))))

(define window (%selected-window))
(define window-low (bitwise-and window 4294967295))
(check "a canonical window handle still works"
       #t
       (number? (%window-buffer window)))
(check "a window handle without its version is rejected"
       (string-append "no such window: " (number->string window-low))
       (error-text (lambda () (%window-buffer window-low))))
(check "a zero window handle is rejected"
       "no such window: 0"
       (error-text (lambda () (%window-recenter! 0))))
(define canonical-buffer (%buffer-create "issue-58-canonical"))
(define buffer-low (bitwise-and canonical-buffer 4294967295))
(check "a canonical buffer handle still works"
       "issue-58-canonical"
       (%buffer-name canonical-buffer))
(check "a buffer handle without its version is rejected"
       (string-append "no such buffer: " (number->string buffer-low))
       (error-text (lambda () (%buffer-name buffer-low))))
(check "a zero buffer handle is rejected"
       "no such buffer: 0"
       (error-text (lambda () (%buffer-name 0))))
