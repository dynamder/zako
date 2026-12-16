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
(check "an undefined diagnostic face id is rejected"
       #t
       (string-contains?
        (error-text (lambda () (%set-diagnostic-face! 1 65535)))
        "unknown face id: 65535"))
(check "a defined diagnostic face id is accepted"
       #t
       (with-handler (lambda (error) #f)
                     (%set-diagnostic-face! 1 (%face-id "default"))
                     #t))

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
(check "an oversized frame width is rejected"
       #t
       (string-contains?
        (error-text (lambda () (%resize-frame! 65535 24)))
        "frame width out of range"))
(check "an oversized frame height is rejected"
       #t
       (string-contains?
        (error-text (lambda () (%resize-frame! 80 65535)))
        "frame height out of range"))
(check "the frame size is unchanged" frame-size (%frame-size))

(check "a negative sleep duration is rejected"
       "sleep duration out of range: -1"
       (error-text (lambda () (%sleep-ms -1))))
(define tasks-before (vector-length (%task-list)))
(check "a negative task sleep duration is rejected"
       "sleep duration out of range: -1"
       (error-text (lambda () (%task-spawn-sleep -1))))
(check "a rejected task sleep creates no task"
       tasks-before
       (vector-length (%task-list)))
(check "a negative tab width is rejected"
       "tab width out of range: -1"
       (error-text (lambda () (%set-display-option! "tab-width" -1))))
(check "a negative truncate-lines value is rejected"
       "display option value out of range: -1"
       (error-text (lambda () (%set-display-option! "truncate-lines" -1))))
(check "a negative search limit is rejected"
       "search limit out of range: -1"
       (error-text (lambda () (%buffer-search-all buffer 0 3 "a" #t -1))))
(check "a negative buffer id reports the raw id"
       "no such buffer: -1"
       (error-text (lambda () (%buffer-name -1))))
