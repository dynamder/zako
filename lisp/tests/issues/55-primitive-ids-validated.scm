;;; IGNORED: run by crates/zako/tests/issues_native.rs.
;;; Regression for #55: Primitive ids are truncated instead of validated (overlay, diagnostic face, negative usize)

(test-start "primitive-ids-validated")

(define (error-text thunk)
  (with-handler (lambda (error) (value->string error)) (thunk) ""))

(define buffer (%buffer-create "issue-55-ids"))
(%buffer-set-text! buffer "abc")
(define overlay (%overlay-add buffer 0 1 "region"))

(check "an out-of-range overlay id is rejected"
       #t
       (string-contains?
        (error-text (lambda () (%overlay-remove buffer (+ overlay 4294967296))))
        "overlay id out of range"))
(check "the rejected overlay removal changes nothing"
       #t
       (%overlay-remove buffer overlay))

(check "an out-of-range diagnostic face id is rejected"
       #t
       (string-contains?
        (error-text (lambda () (%set-diagnostic-face! 1 4294967297)))
        "face id out of range"))
(check "a negative diagnostic face id is rejected"
       #t
       (string-contains?
        (error-text (lambda () (%set-diagnostic-face! 1 -1)))
        "face id out of range"))

(define frame-size (%frame-size))
(check "a negative frame width is rejected"
       #t
       (string-contains?
        (error-text (lambda () (%resize-frame! -1 5)))
        "frame width out of range"))
(check "a negative frame height is rejected"
       #t
       (string-contains?
        (error-text (lambda () (%resize-frame! 80 -1)))
        "frame height out of range"))
(check "a frame width above u16 is rejected instead of clamped"
       #t
       (string-contains?
        (error-text (lambda () (%resize-frame! 65536 24)))
        "frame width out of range"))
(check "a frame height above u16 is rejected instead of clamped"
       #t
       (string-contains?
        (error-text (lambda () (%resize-frame! 80 65536)))
        "frame height out of range"))
(check "the frame size is unchanged" frame-size (%frame-size))
