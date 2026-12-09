;;; P3: task handles are observable, await is synchronous, cancel is cooperative,
;;; and an unawaited completion stays in the table until someone takes it.

(define t (%task-spawn-sleep 30))
(message (vector-ref (%task-await t) 1))
(check-echo "await ok" "ok")
(message (number->string (vector-length (%task-list))))
(check-echo "table empty after await" "0")

(define slow (%task-spawn-sleep 5000))
(%task-cancel slow)
(message (vector-ref (%task-await slow) 1))
(check-echo "cancelled" "cancelled")

(define async-task (%task-spawn-sleep 20))
(%sleep-ms 250)
(message (number->string (vector-length (%task-list))))
(check-echo "completed task remains" "1")
(message (vector-ref (vector-ref (%task-list) 0) 2))
(check-echo "task status" "done")
(%task-take-result async-task)
(message (number->string (vector-length (%task-list))))
(check-echo "table empty after take" "0")
