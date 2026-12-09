;;; harness.scm --- assertions and key input for CLI-driven tests.
;;; Loaded by a test script that runs under `zako --load FILE`.

(define *checks* 0)

(define (check name expected actual)
  (set! *checks* (+ *checks* 1))
  (if (equal? expected actual)
      #t
      (error (string-append name
                            ": expected " (value->string expected)
                            ", got " (value->string actual)))))

(define (check-buffer name text)
  (check name text (buffer-text (current-buffer))))

(define (check-line name index text)
  (check name text (%buffer-line-text (current-buffer) (- index 1))))

(define (check-point name line col)
  (let ((buffer (current-buffer))
        (position (point)))
    (check name
           (list line col)
           (list (+ 1 (%buffer-char-line buffer position))
                 (+ 1 (%buffer-char-col buffer position))))))

(define (check-echo name text)
  (check name text (current-message)))

(define (press spec)
  (for-each handle-key (kbd spec)))

(define (type text)
  (let loop ((index 0))
    (if (< index (string-length text))
        (begin
          (handle-key (string (string-ref text index)))
          (loop (+ index 1))))))

(define (reset-buffer! text)
  (set-buffer (find-buffer "*scratch*"))
  (delete-region 0 (point-max))
  (insert text)
  (goto-char 0))

(provide check check-buffer check-line check-point check-echo press type reset-buffer!)
