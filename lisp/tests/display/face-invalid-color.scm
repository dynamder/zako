;;; A malformed colour is a Scheme error, not a panic that ends the session.

(define (define-face-error foreground)
  (with-handler (lambda (error) (value->string error))
                (%define-face "invalid-colour-test" foreground "" #f #f #f #f)))

(check "non-ascii hex"
       "invalid colour: #ab😀 (expected a colour name or #RRGGBB)"
       (define-face-error "#ab😀"))
(check "short hex"
       "invalid colour: #fff (expected a colour name or #RRGGBB)"
       (define-face-error "#fff"))
(check "non-hex digits"
       "invalid colour: #gggggg (expected a colour name or #RRGGBB)"
       (define-face-error "#gggggg"))
(check "unknown name"
       "invalid colour: gren (expected a colour name or #RRGGBB)"
       (define-face-error "gren"))
(check "no face is registered"
       "unknown face: invalid-colour-test"
       (with-handler (lambda (error) (value->string error))
                     (%face-id "invalid-colour-test")))
(check "session still defines faces"
       #t
       (>= (%define-face "valid-colour-test" "#0aB1c2" "" #f #f #f #f) 8))
