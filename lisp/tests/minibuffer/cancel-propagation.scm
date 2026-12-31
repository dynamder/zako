;;; A provider error propagates out of the minibuffer loop after the loop
;;; clears its active state.

(test-start "minibuffer-cancel-propagation")
(set-buffer (find-buffer "*scratch*"))

(define (minibuffer-active?)
  (if (%minibuffer-state) #t #f))

(check "provider error propagates"
       (list "caught" "provider boom")
       (with-handler
         (lambda (error) (list "caught" (value->string error)))
         (completing-read-provider
          "Pick: " ""
          (lambda (input) (error "provider boom")))))
(check "minibuffer cleared after provider error" #f (minibuffer-active?))
