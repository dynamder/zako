;;; Completion popup positions reuse floating windows and never overlap the minibuffer.

(test-start "completion-popup-position")
(%resize-frame! 80 24)
(set-minibuffer-height! 1)
(set-completion-popup-position! 'below-prompt)
(set-completion-candidate-limit! 17)
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "hello world")
(goto-char 3)
(define content-buffer (current-buffer))
(%session-focus-buffer! content-buffer)

(define items (completion-items-from-strings '("aa" "bb")))
(define state (completion-state-select
               (make-completion-state "Pick: " (completion-static-provider items) "" #t)
               0))
(define carrier (completion-carrier))
(define (minibuffer-rect)
  (let ((rect (%window-rect (minibuffer-window))))
    (list (vector-ref rect 0) (vector-ref rect 1)
          (vector-ref rect 2) (vector-ref rect 3))))

(check "default position" 'below-prompt (completion-popup-position))
(check "default candidate limit" 17 (completion-candidate-limit))
(check "clamp rejects empty range" #f (completion-popup-clamp 3 0 0))
(check "clamp bounds value" 2 (completion-popup-clamp 9 0 2))
(check "clamp keeps value" 1 (completion-popup-clamp 1 0 2))
(check "below-prompt rect" (list 0 7 80 17) (completion-popup-rect state))

(set-completion-popup-position! 'at-point)
(check "at-point rect" (list 3 1 40 2) (completion-popup-rect state))

(set-completion-popup-position! 'above-minibuffer)
(check "above-minibuffer rect" (list 0 21 80 2) (completion-popup-rect state))
(define above-session (completion-carrier-open carrier state))
(completion-carrier-render carrier state above-session)
(%redisplay)
(define above-rect (completion-popup-rect state))
(check "above-minibuffer float" #t
       (string-contains? (%frame-snapshot) "float 1 1:22 80x2 z 100 \"*Completions*\""))
(check "above-minibuffer stays out of prompt row" #t
       (<= (+ (list-ref above-rect 1) (list-ref above-rect 3))
           (list-ref (minibuffer-rect) 1)))
(completion-carrier-close carrier above-session)
(check "above-minibuffer closes" #f (string-contains? (%frame-snapshot) "float "))

(set-completion-popup-position! 'at-point)
(define count-session (completion-carrier-open carrier state))
(%set-minibuffer! #t "Pick: " "")
(completion-carrier-render carrier state count-session)
(%redisplay)
(check "float position still counts on prompt" #t
       (string-prefix? "1/2    Pick: aa" (%frame-row 24)))
(completion-carrier-close carrier count-session)
(%set-minibuffer! #f "" "")
(check "float close removes buffer" #f (find-buffer "*Completions*"))

;; Bottom-of-content popup with a tall minibuffer must stay in the content area.
(set-minibuffer-height! 5)
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert (string-join
         (map (lambda (index) (string-append "line" (number->string index)))
              '(0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19))
         "\n"))
(goto-char 0)
(define edit-buffer (current-buffer))
(goto-char (vector-ref (%buffer-line-bounds edit-buffer 17) 0))
(%redisplay)
(define bottom-rect (completion-popup-rect state))
(check "tall minibuffer popup rect" (list 0 15 40 2) bottom-rect)
(check "tall minibuffer popup fits content" #t
       (<= (+ (list-ref bottom-rect 1) (list-ref bottom-rect 3)) 19))
(define bottom-session (completion-carrier-open carrier state))
(completion-carrier-render carrier state bottom-session)
(%redisplay)
(check "tall minibuffer popup opens" #t
       (string-contains? (%frame-snapshot) "float "))
(completion-carrier-close carrier bottom-session)
(set-minibuffer-height! 1)

;; A custom position function returns a rect; clamping keeps it off the prompt row.
(set-completion-popup-position! (lambda (state) (list 0 0 20 2)))
(check "custom position rect" (list 0 0 20 2) (completion-popup-rect state))
(set-completion-popup-position! (lambda (state) (list 0 23 20 2)))
(check "custom position clamped above minibuffer" (list 0 21 20 2)
       (completion-popup-rect state))
(set-completion-popup-position! (lambda (state) (list 0 0 80 24)))
(check "custom position rejects content overflow" #f
       (completion-popup-rect state))

(set-completion-popup-position! 'below-prompt)
(define position-error
  (with-handler (lambda (error) (value->string error))
                (set-completion-popup-position! 'bogus)))
(check "unknown position reported" #t
       (string-contains? position-error "unknown completion popup position"))

;; No content rows available: geometry refuses and the carrier stays silent.
(%resize-frame! 80 1)
(check "no room at-point rect" #f (completion-popup-rect state))
(set-completion-popup-position! 'above-minibuffer)
(check "no room above-minibuffer rect" #f (completion-popup-rect state))
(define no-room-session (completion-carrier-open carrier state))
(completion-carrier-render carrier state no-room-session)
(check "no room skips float" #f (string-contains? (%frame-snapshot) "float "))
(completion-carrier-close carrier no-room-session)
(%resize-frame! 80 24)
(set-completion-popup-position! 'below-prompt)
(set-minibuffer-height! 1)
