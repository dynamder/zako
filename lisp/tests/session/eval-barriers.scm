;;; Eval runs at command-loop barriers, async events are dispatched before the
;;; next check, and file insertion is an in-band action.

(define (next-async-event)
  (let loop ()
    (let ((event (%next-event)))
      (if (string=? (vector-ref event 0) "async")
          event
          (loop)))))

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(on-async 'ping (lambda (payload) (message (string-append "got " payload))))
(%post-async "ping" "pong")
(let ((event (next-async-event)))
  (dispatch-async! (vector-ref event 1) (vector-ref event 2)))
(check-echo "async message" "got pong")

(on-async 'insert-async (lambda (payload) (insert payload)))
(%post-async "insert-async" "X")
(let ((event (next-async-event)))
  (dispatch-async! (vector-ref event 1) (vector-ref event 2)))
(insert "a")
(check-line "async insert before key" 1 "Xa")

(delete-region 0 (point-max))
(insert-file-contents "lisp/tests/fixtures/lines-100.txt")
(goto-char 0)
(check-line "first fixture line" 1 "line 01")
(check-line "last fixture line" 100 "line 100")
