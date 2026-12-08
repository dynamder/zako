;;; messages.scm --- echo area plus a small *messages* log.

(require "util.scm")

(define *messages* '())
(define *message-limit* 200)

(define (clear-echo)
  (%set-echo! "" #f))

(define (message text)
  (set! *messages* (cons text *messages*))
  (if (> (length *messages*) *message-limit*)
      (set! *messages* (list-take *messages* *message-limit*))
      #f)
  (%set-echo! text #f)
  text)

(define (error-message text)
  (set! *messages* (cons text *messages*))
  (%set-echo! text #t)
  text)

(define (message* . parts)
  (message (apply string-append (map value->string parts))))

(define (current-message)
  (if (null? *messages*) "" (car *messages*)))

(define (messages-list) *messages*)

(provide clear-echo message error-message message* current-message messages-list)
