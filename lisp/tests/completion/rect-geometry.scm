;;; The below-prompt candidate rect tracks the live minibuffer window geometry.

(test-start "completion-rect-geometry")
(%resize-frame! 80 24)
(set-minibuffer-height! 1)
(set-completion-popup-position! 'below-prompt)
(set-completion-candidate-limit! 17)
(set-buffer (find-buffer "*scratch*"))

(define carrier (completion-carrier))

(define (mb-rect)
  (let ((rect (%window-rect (minibuffer-window))))
    (list (vector-ref rect 0)
          (vector-ref rect 1)
          (vector-ref rect 2)
          (vector-ref rect 3))))

(define items
  (map (lambda (index)
         (completion-item index
                          (string-append "item-" (number->string index))
                          "" ""))
       '(0 1 2 3 4)))
(define state
  (completion-state-select
   (make-completion-state "Pick: " (completion-static-provider items) "" #t)
   0))

(define session (completion-carrier-open carrier state))
(completion-carrier-render carrier state session)
(%redisplay)
(check "drawn rect" (list 0 7 80 17) (completion-popup-rect state))
(check "drawn minibuffer" (list 0 6 80 18) (mb-rect))

(set-minibuffer-height! 5)
(check "externally shrunk minibuffer" (list 0 19 80 5) (mb-rect))
(check "rect follows live minibuffer height" (list 0 20 80 4)
       (completion-popup-rect state))

(set-minibuffer-height! 1)
(check "rect refuses with no candidate rows" #f (completion-popup-rect state))

(set-minibuffer-height! 18)
(completion-carrier-update carrier state session)
(%redisplay)
(check "update restores rect" (list 0 7 80 17) (completion-popup-rect state))

(set-minibuffer-height! 5)
(completion-carrier-update carrier state session)
(%redisplay)
(check "update recomputes session rect" (list 0 7 80 17)
       (completion-popup-rect state))

(%resize-frame! 80 10)
(check "frame shrink clamps minibuffer" (list 0 0 80 10) (mb-rect))
(check "rect follows clamped frame" (list 0 1 80 9)
       (completion-popup-rect state))
(%resize-frame! 80 24)
(check "rect returns after frame grow" (list 0 7 80 17)
       (completion-popup-rect state))

(completion-carrier-close carrier session)
(check "close restores minibuffer height" 1 (minibuffer-height))

(define zero-state
  (make-completion-state "Pick: " (completion-static-provider '()) "" #t))
(check "zero rect before render" #f (completion-popup-rect zero-state))
(define zero-session (completion-carrier-open carrier zero-state))
(completion-carrier-render carrier zero-state zero-session)
(%redisplay)
(check "zero rect after render" #f (completion-popup-rect zero-state))
(check "zero height" 1 (minibuffer-height))
(completion-carrier-close carrier zero-session)
