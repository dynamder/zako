;;; events.scm --- the input stream, with asynchronous events dispatched by
;;; topic. Background subsystems (LSP, timers) post into the same channel; the
;;; keymap never sees those.

(require "util.scm")
(require "messages.scm")
(require "window.scm")
(require "state.scm")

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

(define (dispatch-async! topic payload)
  (let ((handler (alist-get (async-topic topic) *async-handlers* #f)))
    (if handler
        (handler payload)
        (message (string-append "Unhandled async event: " topic)))))

;; The only blocking point in the editor: skip async events (dispatching them)
;; until real input arrives, so background work never starves the keyboard.
(define (next-event)
  (let loop ((event (%next-event)))
    (if (string=? (vector-ref event 0) "async")
        (begin
          (dispatch-async! (vector-ref event 1) (vector-ref event 2))
          ;; Async work can change the buffer; refresh before the next check
          ;; or commit sees the cached mode-line text.
          (refresh-modelines)
          (loop (%next-event)))
        event)))

;; Headless `eval:` steps arrive as async events so they run between two
;; commands, where the Steel engine is not already executing.
(on-async 'zako-session/eval
  (lambda (source)
    (with-handler
      (lambda (error) (%session-eval-failed! (value->string error)))
      (eval (read (open-input-string source))))))

;; CLI / AI eval requests. The eval runs in the client's private context
;; buffer; the request id stays in the runtime and the result is sent back
;; through the transport.
(on-async 'zako-client/eval
  (lambda (source)
    (%client-eval-begin!)
    (with-handler
      (lambda (error)
        (%client-eval-failed! (value->string error))
        (%client-eval-end!))
      (begin
        (%client-eval-result! (value->string (eval (read (open-input-string source)))))
        (%client-eval-end!)))))

;; The Rust side serializes this value; Scheme owns the shape.
(on-async 'zako-client/state
  (lambda (_)
    (%client-state-result! (zako-state))))

(provide
  on-async off-async next-event dispatch-async!)
