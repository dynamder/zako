;;; Candidates render below the prompt inside the minibuffer window.

(test-start "completion-prompt-list")
(%resize-frame! 80 24)
(set-minibuffer-height! 1)
(set-completion-popup-position! 'below-prompt)
(set-completion-candidate-limit! 17)
(set-buffer (find-buffer "*scratch*"))

(define carrier (completion-carrier))
(define (rect-of window)
  (let ((rect (%window-rect window)))
    (list (vector-ref rect 0)
          (vector-ref rect 1)
          (vector-ref rect 2)
          (vector-ref rect 3))))

(define items
  (list (completion-item 0 "alpha" "C-x a" "First line\nsecond line")
        (completion-item 1 "beta" "" "Beta doc")
        (completion-item 2 "gamma" "C-c g" "Gamma doc")))
(define state
  (completion-state-select
   (make-completion-state "Pick: " (completion-static-provider items) "" #t)
   0))
(define session (completion-carrier-open carrier state))
(completion-carrier-render carrier state session)
(%redisplay)

(check "candidate window height" 18 (minibuffer-height))
(check "candidate window rect" (list 0 6 80 18) (rect-of (minibuffer-window)))
(check "prompt row count" "1/3    Pick: alpha" (%frame-row 7))
(check "selected candidate row" #t
       (string-prefix? "alpha (C-x a)         First line" (%frame-row 8)))
(check "detail truncates at newline" #f
       (string-contains? (%frame-row 8) "second line"))
(check "second candidate row" #t
       (string-prefix? (string-append "beta" (replicate " " 18) "Beta doc")
                       (%frame-row 9)))
(check "third candidate row" #t
       (string-prefix? "gamma (C-c g)         Gamma doc" (%frame-row 10)))
(check "unused candidate row blank" "" (%frame-row 11))

(check-face "count face" 7 1 "completion-count")
(check-face "prompt face after count" 7 8 "minibuffer-prompt")
(check-face "input face after prompt" 7 14 "minibuffer")
(check-face "selected row highlight" 8 1 "completion-selection")
(check-face "selected row extends right" 8 80 "completion-selection")
(check-face "unselected row default" 9 1 "default")
(check-face "unselected row default right" 9 80 "default")
(check "state prompt excludes count" (list "Pick: " "alpha")
       (let ((value (%minibuffer-state)))
         (list (vector-ref value 0) (vector-ref value 1))))

(define snapshot (%frame-snapshot))
(check "snapshot selection run" #t
       (string-contains? snapshot "face 8 1 80 completion-selection"))
(check "snapshot count run" #t
       (string-contains? snapshot "face 7 1 7 completion-count"))
(check "snapshot prompt run" #t
       (string-contains? snapshot "face 7 8 6 minibuffer-prompt"))

(completion-carrier-close carrier session)
(check "height restored on close" 1 (minibuffer-height))
(check "minibuffer cleared on close" "" (minibuffer-content))
(check "tiled window restored" (list 0 0 80 23) (rect-of (selected-window)))

(define zero-state
  (make-completion-state "Pick: " (completion-static-provider '()) "" #t))
(define zero-session (completion-carrier-open carrier zero-state))
(completion-carrier-render carrier zero-state zero-session)
(%redisplay)
(check "zero candidates keep height 1" 1 (minibuffer-height))
(check "zero candidates count" "*/0    Pick: " (%frame-row 24))
(check-face "zero count face" 24 1 "completion-count")
(check-face "zero prompt face" 24 8 "minibuffer-prompt")
(completion-carrier-close carrier zero-session)

(define static-zero-state
  (make-completion-state "Pick: " (completion-static-provider '()) "" #f))
(define static-zero-session (completion-carrier-open carrier static-zero-state))
(completion-carrier-render carrier static-zero-state static-zero-session)
(%redisplay)
(check "non-completing zero count marker" "!/0    Pick: " (%frame-row 24))
(completion-carrier-close carrier static-zero-session)

(define empty-prompt-state
  (make-completion-state "" (completion-static-provider '()) "" #t))
(define empty-prompt-session (completion-carrier-open carrier empty-prompt-state))
(completion-carrier-render carrier empty-prompt-state empty-prompt-session)
(%redisplay)
(check "empty prompt count only" "*/0    " (%frame-row 24))
(check "empty prompt state" (list "" "")
       (let ((value (%minibuffer-state)))
         (list (vector-ref value 0) (vector-ref value 1))))
(completion-carrier-close carrier empty-prompt-session)

(define one-state
  (completion-state-select
   (make-completion-state "One: "
                          (completion-static-provider
                           (completion-items-from-strings '("only")))
                          "" #t)
   0))
(define one-session (completion-carrier-open carrier one-state))
(completion-carrier-render carrier one-state one-session)
(%redisplay)
(check "one candidate height" 18 (minibuffer-height))
(check "one candidate count" "1/1    One: only" (%frame-row 7))
(check "one candidate row" #t (string-prefix? "only" (%frame-row 8)))
(completion-carrier-close carrier one-session)

(define long-detail-state
  (completion-state-select
   (make-completion-state "Long: "
                          (completion-static-provider
                           (list (completion-item 0 "long" "" (replicate "x" 100))))
                          "" #t)
   0))
(define long-session (completion-carrier-open carrier long-detail-state))
(completion-carrier-render carrier long-detail-state long-session)
(%redisplay)
(check "right column truncates with ellipsis" #t
       (string-contains? (%frame-row 8)
                         (string-append (replicate "x" 39) "…")))
(check "right column drops excess" #f
       (string-contains? (%frame-row 8) (replicate "x" 40)))
(completion-carrier-close carrier long-session)

(define short-item (completion-item 0 "a" "" "doc"))
(define wide-item (completion-item 1 "abcdefghijklmnopqrstu" "" "doc"))
(define (item-state item)
  (completion-state-select
   (make-completion-state "Width: " (completion-static-provider (list item)) "" #t)
   0))
(define width-session (completion-carrier-open carrier (item-state short-item)))
(define width-state (item-state short-item))
(completion-carrier-render carrier width-state width-session)
(check "initial column width" #t
       (string-prefix? (string-append "a" (replicate " " 21) "doc")
                       (%buffer-line-text (minibuffer-buffer) 1)))
(define wide-state (item-state wide-item))
(completion-carrier-update carrier wide-state width-session)
(check "column width rounds up" #t
       (string-prefix? (string-append "abcdefghijklmnopqrstu" (replicate " " 11) "doc")
                       (%buffer-line-text (minibuffer-buffer) 1)))
(define narrow-state (item-state short-item))
(completion-carrier-update carrier narrow-state width-session)
(check "column width never shrinks" #t
       (string-prefix? (string-append "a" (replicate " " 31) "doc")
                       (%buffer-line-text (minibuffer-buffer) 1)))
(completion-carrier-close carrier width-session)

(define many-items
  (map (lambda (index)
         (completion-item index (string-append "item" (number->string index)) "" ""))
       '(0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19
         20 21 22 23 24 25 26 27 28 29)))
(define many-base
  (make-completion-state "Many: " (completion-static-provider many-items) "" #t))
(define many-state (completion-state-select many-base 20))
(define many-session (completion-carrier-open carrier many-state))
(completion-carrier-render carrier many-state many-session)
(%redisplay)
(check "many height capped at limit" 18 (minibuffer-height))
(check "many count prompt" "21/30  Many: item20" (%frame-row 7))
(check "margin scroll top row" #t (string-prefix? "item6" (%frame-row 8)))
(check "margin scroll bottom row" #t (string-prefix? "item22" (%frame-row 24)))
(check-face "margin scrolled selection" 22 1 "completion-selection")
(check-face "margin scrolled top plain" 8 1 "default")
(completion-carrier-update carrier (completion-state-select many-base 0) many-session)
(%redisplay)
(check "scroll back to top" #t (string-prefix? "item0" (%frame-row 8)))
(check-face "top selected highlight" 8 1 "completion-selection")
(define end-state (completion-state-select many-base 29))
(completion-carrier-update carrier end-state many-session)
(%redisplay)
(check "scroll to end" #t (string-prefix? "item13" (%frame-row 8)))
(check "scroll end last row" #t (string-prefix? "item29" (%frame-row 24)))
(check-face "end selected highlight" 24 1 "completion-selection")
(define wrapped-state (completion-state-cycle end-state 1))
(check "cycle wraps to first" 0 (completion-state-selected wrapped-state))
(completion-carrier-update carrier wrapped-state many-session)
(%redisplay)
(check "wrapped row returns to top" #t (string-prefix? "item0" (%frame-row 8)))
(completion-carrier-close carrier many-session)

(set-completion-candidate-limit! 3)
(define limited-state (completion-state-select
                       (make-completion-state "Many: " (completion-static-provider
                                                        (map (lambda (index)
                                                               (completion-item index (string-append "item" (number->string index)) "" ""))
                                                             '(0 1 2 3 4 5 6 7 8 9)))
                                              "" #t)
                       4))
(define limited-session (completion-carrier-open carrier limited-state))
(completion-carrier-render carrier limited-state limited-session)
(%redisplay)
(check "configured limit height" 4 (minibuffer-height))
(check "configured limit prompt row" #t
       (string-prefix? "5/10   Many: item4" (%frame-row 21)))
(check "configured limit first visible" #t (string-prefix? "item3" (%frame-row 22)))
(check-face "configured limit selection" 23 1 "completion-selection")
(check "configured limit last visible" #t (string-prefix? "item5" (%frame-row 24)))
(completion-carrier-close carrier limited-session)
(set-completion-candidate-limit! 17)

(define five-state (completion-state-select (make-completion-state
                                             "Resize: " (completion-static-provider
                                                         (map (lambda (index)
                                                                (completion-item index (string-append "item" (number->string index)) "" ""))
                                                              '(0 1 2 3 4)))
                                             "" #t)
                                            0))
(define resize-session (completion-carrier-open carrier five-state))
(completion-carrier-render carrier five-state resize-session)
(%redisplay)
(check "tall minibuffer" 18 (minibuffer-height))
(%resize-frame! 80 10)
(completion-carrier-update carrier five-state resize-session)
(check "height clamps to short frame" 10 (minibuffer-height))
(%resize-frame! 80 24)
(completion-carrier-update carrier five-state resize-session)
(check "height restores after frame grows" 18 (minibuffer-height))
(completion-carrier-close carrier resize-session)

(define limit-error
  (with-handler (lambda (error) (value->string error))
                (set-completion-candidate-limit! 0)))
(check "invalid limit reported" #t
       (string-contains? limit-error "completion candidate limit"))
