;;; Regression for malformed manual data: actionable error and healthy reader

(test-start "malformed-manual-reader")

(define (capture thunk)
  (with-handler (lambda (error) (value->string error))
                (thunk)
                (current-message)))

(define open-result (capture doc-open-manual))
(define show-result (capture (lambda () (doc-show "ghost" #f))))

(check "malformed manual data is reported"
       #t
       (or (string-contains? open-result "malformed")
           (string-contains? show-result "malformed")))
(check "malformed manual does not leak raw reader errors"
       #f
       (or (string-contains? open-result "cdr expects")
           (or (string-contains? open-result "Cannot convert steel value")
               (or (string-contains? show-result "cdr expects")
                   (string-contains? show-result "Cannot convert steel value")))))
(check "malformed manual does not leak raw list-ref errors"
       #f
       (or (string-contains? open-result "list-ref")
           (string-contains? show-result "list-ref")))
(check "malformed manual does not execute injected code"
       'unbound
       (with-handler (lambda (error) 'unbound) (eval 'doc-injected)))
(check "reader parses valid text after malformed manual probes"
       42
       (read (open-input-string "42")))
(check "reader still parses a second datum"
       43
       (read (open-input-string "43")))
