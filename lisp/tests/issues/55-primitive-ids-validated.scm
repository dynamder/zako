;;; Regression for #55: Primitive ids are truncated instead of validated (overlay, diagnostic face, negative usize)

(test-start "primitive-ids-validated")

(define buffer (%buffer-create "issue-55-ids"))
(%buffer-set-text! buffer "abc")
(define overlay (%overlay-add buffer 0 1 "region"))

(check "an out-of-range overlay id is rejected"
       #t
       (with-handler (lambda (error) #t)
                     (%overlay-remove buffer (+ overlay 4294967296))
                     #f))

(check "an out-of-range diagnostic face id is rejected"
       #t
       (with-handler (lambda (error) #t)
                     (%set-diagnostic-face! 1 4294967297)
                     #f))

(define frame-size (%frame-size))
(check "a negative frame width is rejected"
       #t
       (with-handler (lambda (error) #t)
                     (%resize-frame! -1 5)
                     #f))
(check "the frame size is unchanged" frame-size (%frame-size))
