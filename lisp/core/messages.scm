;;; messages.scm --- echo area plus a small *messages* log.

(require "util.scm")

(define *messages* '())
(define *message-limit* 200)

(define (clear-echo)
  (%set-echo! "" #f))

(define (record-message text is-error)
  (set! *messages* (cons text *messages*))
  (if (> (length *messages*) *message-limit*)
      (set! *messages* (list-take *messages* *message-limit*))
      #f)
  (%set-echo! text is-error)
  text)

(define (message text)
  (record-message text #f))

(define (error-message text)
  (record-message text #t))

(define (message* . parts)
  (message (apply string-append (map value->string parts))))

(define (current-message)
  (if (null? *messages*) "" (car *messages*)))

(define (messages-list) *messages*)

(provide clear-echo message error-message message* current-message messages-list)
