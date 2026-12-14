;;; IGNORED: run by crates/zako/tests/issues_native.rs.
;;; Regression for #59: %set-buffer-name! allows duplicate names and %buffer-find picks the first

(test-start "buffer-names-stay-unique")

(define first (%buffer-create "dup"))
(define second (%buffer-create "dup"))

(define (rename! id name)
  (with-handler (lambda (error) #f)
                (%set-buffer-name! id name)
                #t))

(check "renaming to a new name succeeds" #t (rename! first "same"))
(check "renaming to a taken name succeeds with a suffix"
       #t
       (rename! second "same"))

(define first-name (%buffer-name first))
(define second-name (%buffer-name second))
(check "the first rename keeps the requested name" "same" first-name)
(check "the second rename gets the numbered suffix" "same<2>" second-name)
(check "a rename collision leaves distinct names"
       #t
       (not (string=? first-name second-name)))
(check "the first buffer stays reachable by name" first (%buffer-find first-name))
(check "the second buffer stays reachable by name" second (%buffer-find second-name))
(check "renaming a buffer to its own name keeps it"
       "same<2>"
       (begin (rename! second "same<2>") (%buffer-name second)))
