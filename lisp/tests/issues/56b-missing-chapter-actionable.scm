;;; Regression for #56 follow-up: a missing chapter names the chapter, not the manual

(test-start "missing-chapter-actionable")

(define result
  (with-handler (lambda (error) (value->string error))
                (doc-show "ghost" #t)
                (current-message)))
(check "missing chapter names the chapter" #t (string-contains? result "ghost"))
(check "missing chapter is not reported as a missing manual"
       #f
       (string=? result "Manual is not installed"))
