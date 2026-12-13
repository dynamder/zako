;;; Regression for #59: %set-buffer-name! allows duplicate names and %buffer-find picks the first

(test-start "buffer-names-stay-unique")

(define first (%buffer-create "dup"))
(define second (%buffer-create "dup"))

(define (rename! id name)
  (with-handler (lambda (error) #f)
                (%set-buffer-name! id name)
                #t))

(rename! first "same")
(rename! second "same")

(define first-name (%buffer-name first))
(define second-name (%buffer-name second))
(check "a rename collision leaves distinct names"
       #t
       (not (string=? first-name second-name)))
(check "the first buffer stays reachable by name" first (%buffer-find first-name))
(check "the second buffer stays reachable by name" second (%buffer-find second-name))
