;;; Both normal and error messages obey the *messages* log limit.

(test-start "message-limit")

(let loop ((index 0))
  (if (< index 250)
      (begin
        (error-message (string-append "error " (number->string index)))
        (loop (+ index 1)))
      #t))

(check "error messages respect the log limit" #t
       (<= (length (messages-list)) 200))
(check "latest error stays visible" "error 249" (current-message))
