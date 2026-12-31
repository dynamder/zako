;;; Count prefix, explicit activation and M-x command annotations.

(test-start "minibuffer-prompt-count")
(%resize-frame! 80 24)
(set-minibuffer-height! 1)
(set-completion-popup-position! 'below-prompt)
(set-completion-candidate-limit! 17)
(set-buffer (find-buffer "*scratch*"))

(define (active?)
  (if (%minibuffer-state) #t #f))
(define (state-parts)
  (let ((value (%minibuffer-state)))
    (if value
        (list (vector-ref value 0) (vector-ref value 1))
        #f)))

(%set-minibuffer! #f "" "")
(%set-minibuffer-active! #t)
(check "explicit activation with empty content" #t (active?))
(check "empty prompt and input state" (list "" "") (state-parts))
(set-minibuffer-active! #f)
(check "explicit deactivation" #f (active?))

(define captures (box '()))
(define (capture name)
  (set-box! captures
            (append (unbox captures)
                    (list (list name
                                (minibuffer-height)
                                (%frame-row 7)
                                (%frame-row 8)
                                (%frame-row 9)
                                (%frame-face 8 1)
                                (%frame-face 9 1)
                                (state-parts))))))
(define stage (box 0))
(define previous-next-event %next-event)
(set! %next-event
  (lambda ()
    (let ((current (unbox stage)))
      (set-box! stage (+ current 1))
      (cond
        ((= current 0) (vector "key" "s" "press"))
        ((= current 1) (vector "key" "p" "press"))
        ((= current 2) (vector "key" "l" "press"))
        ((= current 3) (vector "key" "i" "press"))
        ((= current 4) (vector "key" "t" "press"))
        ((= current 5) (vector "key" "Tab" "press"))
        ((= current 6)
         (capture "after-tab")
         (vector "key" "Down" "press"))
        ((= current 7)
         (capture "after-down")
         (vector "key" "C-g" "press"))
        (else (vector "quit"))))))

(run-command 'execute-extended-command)
(set! %next-event previous-next-event)

(define results (unbox captures))
(check "captured two frames" 2 (length results))
(define after-tab (list-ref results 0))
(define after-down (list-ref results 1))
(check "M-x list height" 18 (list-ref after-tab 1))
(check "M-x prompt-selected count" #t
       (string-prefix? "*/2    M-x split-window-" (list-ref after-tab 2)))
(check "M-x candidate binding" #t
       (string-contains? (list-ref after-tab 3) "split-window-right (C-x 3)"))
(check "M-x candidate doc first line" #t
       (string-contains? (list-ref after-tab 3) "Split the selected window side by side."))
(check "M-x second candidate" #t
       (string-contains? (list-ref after-tab 4) "split-window-below (C-x 2)"))
(check "M-x prompt-selected row plain" "default" (list-ref after-tab 5))
(check "M-x prompt-selected second plain" "default" (list-ref after-tab 6))
(check "M-x state ignores candidates" (list "M-x " "split-window-")
       (list-ref after-tab 7))

(check "M-x selected count" #t
       (string-prefix? "1/2    M-x split-window-right" (list-ref after-down 2)))
(check "M-x selected row highlight" "completion-selection" (list-ref after-down 5))
(check "M-x unselected row plain" "default" (list-ref after-down 6))
(check "M-x selected state" (list "M-x " "split-window-right")
       (list-ref after-down 7))

(check "M-x quit restores height" 1 (minibuffer-height))
(check "M-x quit clears minibuffer" #f (active?))
(check "M-x quit clears content" "" (minibuffer-content))
