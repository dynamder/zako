;;; Regression for #56: opening the manual without lisp/doc reports a raw IO error

(test-start "missing-manual-actionable-error")

(define result
  (with-handler (lambda (error) (value->string error))
                (doc-open-manual)
                (current-message)))
(check "missing manual is reported as not installed"
       "Manual is not installed"
       result)
