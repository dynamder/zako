;;; The interactive Dish prompt uses the completion framework over directory entries.

(test-start "dish-interactive-prompt")
(%resize-frame! 80 24)
(set-minibuffer-height! 1)
(set-completion-popup-position! 'below-prompt)
(set-completion-candidate-limit! 17)
(set-buffer (find-buffer "*scratch*"))

(define root (test-dir "dish-prompt"))
(delete-path root #t)
(make-directory root)
(test-write (string-append root "alpha.scm") "a")
(test-write (string-append root "alpine.scm") "b")
(test-write (string-append root "alps.txt") "c")

(define prompt "Dish directory: ")

(define (state-parts)
  (let ((value (%minibuffer-state)))
    (if value
        (list (vector-ref value 0) (vector-ref value 1))
        #f)))

(define (script events captures thunk)
  (let ((previous %next-event)
        (index (box 0)))
    (set! %next-event
          (lambda ()
            (let ((current (unbox index)))
              (set-box! index (+ current 1))
              (if (assoc current captures)
                  (set-box! (cdr (assoc current captures))
                            (list (state-parts)
                                  (minibuffer-height)
                                  (buffer-text (minibuffer-buffer))))
                  #f)
              (if (< current (length events))
                  (vector "key" (list-ref events current) "press")
                  (vector "quit")))))
    (let ((outcome
           (with-handler
             (lambda (error) (cons 'error (value->string error)))
             (cons 'value (thunk)))))
      (set! %next-event previous)
      outcome)))

(define initial (box #f))
(define after-tab (box #f))
(define after-second-tab (box #f))
(define after-down (box #f))
(define outcome
  (script '("Tab" "Tab" "Down" "Enter")
          (list (cons 0 initial)
                (cons 1 after-tab)
                (cons 2 after-second-tab)
                (cons 3 after-down))
          (lambda () (dish-read-directory root))))

(define abs-root (cadr (list-ref (unbox initial) 0)))
(check "prompt name" prompt (car (list-ref (unbox initial) 0)))
(check "prompt starts at directory with trailing separator" #t
       (if (or (string-suffix? "/" abs-root) (string-suffix? "\\" abs-root)) #t #f))
(check "prompt accepted selection" (cons 'value (string-append abs-root "alpine.scm"))
       outcome)

(check "tab extends common prefix" (string-append abs-root "alp")
       (cadr (list-ref (unbox after-tab) 0)))
(check "tab shows candidate window" #t
       (> (list-ref (unbox after-tab) 1) 1))
(check "tab lists matching entries" #t
       (let ((text (list-ref (unbox after-tab) 2)))
         (and (string-contains? text "alpha.scm")
              (string-contains? text "alpine.scm")
              (string-contains? text "alps.txt"))))

(check "second tab selects first candidate" (string-append abs-root "alpha.scm")
       (cadr (list-ref (unbox after-second-tab) 0)))
(check "second tab reports incomplete" "Incomplete" (current-message))
(check "down selects second candidate" (string-append abs-root "alpine.scm")
       (cadr (list-ref (unbox after-down) 0)))
(check "candidate window still open" #t
       (> (list-ref (unbox after-down) 1) 1))

(check "accepted prompt closes minibuffer" 1 (minibuffer-height))
(check "accepted prompt clears state" #f (%minibuffer-state))

(define cancelled
  (script '("C-g") '() (lambda () (dish-read-directory root))))
(check "C-g cancels prompt" (cons 'error "Quit") cancelled)
(check "cancelled prompt closes minibuffer" 1 (minibuffer-height))
(check "cancelled prompt clears state" #f (%minibuffer-state))

(define executed
  (script '("Enter") '() (lambda () (run-command 'dish))))
(check "dish command runs" 'value (car executed))
(check "dish command opens dish buffer" 'dish-mode (major-mode))
(check-echo-prefix "dish command echo" "Dish: ")
(define cwd-name (buffer-name (current-buffer)))
(dish-quit)
(check "dish quit returns to scratch" "*scratch*" (buffer-name (current-buffer)))
(check "dish quit kills cwd buffer" #f (find-buffer cwd-name))

(minibuffer-clear-history! prompt)
(delete-path root #t)
