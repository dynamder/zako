;;; Process handles expose viewer-scoped output/exit events and a finite task
;;; form; the script skips when the test runner provides no Python.

(define python (%getenv "ZAKO_TEST_PYTHON"))
(test-start "process")

(define (payload-split payload)
  (let loop ((index 0))
    (if (char=? (string-ref payload index) #\tab)
        (cons (string->number (substring payload 0 index))
              (substring payload (+ index 1) (string-length payload)))
        (loop (+ index 1)))))

(define process-id #f)
(define out-text "")
(define err-text "")
(define exit-value #f)

(on-async 'zako-process/stdout
  (lambda (payload)
    (let ((parts (payload-split payload)))
      (if (= (car parts) process-id)
          (set! out-text (string-append out-text (cdr parts)))))))

(on-async 'zako-process/stderr
  (lambda (payload)
    (let ((parts (payload-split payload)))
      (if (= (car parts) process-id)
          (set! err-text (string-append err-text (cdr parts)))))))

(on-async 'zako-process/exit
  (lambda (payload)
    (let ((parts (payload-split payload)))
      (if (= (car parts) process-id)
          (set! exit-value (string->number (cdr parts)))))))

(define (next-async-event)
  (let loop ()
    (let ((event (%next-event)))
      (if (string=? (vector-ref event 0) "async")
          event
          (loop)))))

(define (pump-until-exit)
  (if (not exit-value)
      (let ((event (next-async-event)))
        (dispatch-async! (vector-ref event 1) (vector-ref event 2))
        (pump-until-exit))))

(define (process-row id)
  (let loop ((rows (vector->list (%process-list))))
    (cond ((null? rows) #f)
          ((= (vector-ref (car rows) 0) id) (car rows))
          (else (loop (cdr rows))))))

(if (string=? python "")
    (display "SKIP process: ZAKO_TEST_PYTHON is not set\n")
    (begin
     (let* ((script "import sys; sys.stdout.buffer.write(b'out'+bytes([10])); sys.stderr.buffer.write(b'err'+bytes([10])); sys.exit(3)")
           (task (%task-spawn-process python (list "-c" script) "" '()))
           (result (%task-await task)))
      (check "task kind" "process" (vector-ref result 0))
      (check "task status" "ok" (vector-ref result 1))
      (check "task exit code" 3 (vector-ref result 2))
      (check "task stdout" "out\n" (vector-ref result 3))
      (check "task stderr" "err\n" (vector-ref result 4)))
    (let* ((script "import sys; sys.stdout.buffer.write(b'out'+bytes([10])); sys.stderr.buffer.write(b'err'+bytes([10])); sys.exit(3)")
           (p (%process-start python (list "-c" script) "" '())))
      (set! process-id p)
      (pump-until-exit)
      (check "stream stdout" "out\n" out-text)
      (check "stream stderr" "err\n" err-text)
      (check "stream exit" 3 exit-value)
      (let ((rows (vector->list (%process-list))))
        (check "process row count" 1 (length rows))
        (check "process row id" p (vector-ref (car rows) 0))
        (check "process row status" "exited" (vector-ref (car rows) 2))
        (check "process row exit" 3 (vector-ref (car rows) 3))))
    (let ((slow (%process-start python (list "-c" "import time; time.sleep(5)") "" '())))
      (set! out-text "")
      (set! err-text "")
      (set! exit-value #f)
      (set! process-id slow)
      (check "slow is running" "running"
             (vector-ref (process-row slow) 2))
      (%process-write slow "hello\n")
      (%process-kill slow)
      (pump-until-exit)
      (check "killed exits" #t (number? exit-value))
      (check "killed status" "exited"
             (vector-ref (process-row slow) 2)))))
