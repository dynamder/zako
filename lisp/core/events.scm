;;; events.scm --- the input stream, with asynchronous events dispatched by
;;; topic. Background subsystems (LSP, timers) post into the same channel; the
;;; keymap never sees those.

(require "util.scm")
(require "messages.scm")
(require "window.scm")
(require "hooks.scm")

;; topic symbol -> (lambda (payload) ...)
(define *async-handlers* '())

;; Rust posts topics as strings; Scheme writes them as symbols. Normalise at
;; the boundary so both spellings address the same handler.
(define (async-topic topic)
  (if (string? topic) (string->symbol topic) topic))

(define (on-async topic handler)
  (set! *async-handlers* (alist-set (async-topic topic) handler *async-handlers*))
  (async-topic topic))

(define (off-async topic)
  (set! *async-handlers* (alist-remove (async-topic topic) *async-handlers*))
  (async-topic topic))

(define dispatch-async!
  (let ((end-async %end-async-event!)
        (enter-scope %async-scope-enter!)
        (leave-scope %async-scope-leave!))
    (lambda (topic payload)
      (let ((handler (alist-get (async-topic topic) *async-handlers* #f)))
        (if handler
            (dynamic-wind
              (lambda () (enter-scope))
              (lambda () (handler payload))
              (lambda ()
                (leave-scope)
                (end-async)))
            (begin
              (message (string-append "Unhandled async event: " topic))
              (end-async)))))))

;; The only blocking point in the editor: skip async events (dispatching them)
;; until real input arrives, so background work never starves the keyboard.
;; Client eval lifecycle primitives and async dispatch primitives live only in
;; these closures; the names are scrubbed from the global environment after the
;; core loads.
(define next-event
  (let ((begin-eval %client-eval-begin!)
        (end-eval %client-eval-end!)
        (result-eval %client-eval-result!)
        (failed-eval %client-eval-failed!))
    (define (run-client-eval! token)
      (let ((source (with-handler (lambda (error) #f) (begin-eval token))))
        (if source
            (with-handler
              (lambda (error)
                (failed-eval token (value->string error))
                (end-eval token))
              (begin
                (result-eval token (value->string (eval-string source)))
                (end-eval token)))
            #f)))
    (lambda ()
      (let loop ()
        (run-hooks 'before-event-hook)
        (let ((event (%next-event)))
          (if (string=? (vector-ref event 0) "async")
              (let ((topic (vector-ref event 1))
                    (payload (vector-ref event 2)))
                (if (string=? topic "zako-client/eval")
                    (run-client-eval! payload)
                    (dispatch-async! topic payload))
                ;; Async work can change the buffer; refresh before the next check
                ;; or commit sees the cached mode-line text.
                (refresh-modelines)
                (loop))
              event))))))

(define (key-triggers-command? event)
  (not (string=? (vector-ref event 2) "release")))

(provide
  on-async off-async next-event dispatch-async! key-triggers-command?)
