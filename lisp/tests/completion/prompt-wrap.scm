;;; Prompt-line wrapping (rule 6), right-column fitting and live rect geometry.

(test-start "completion-prompt-wrap")
(%resize-frame! 80 24)
(set-minibuffer-height! 1)
(set-completion-popup-position! 'below-prompt)
(set-completion-candidate-limit! 17)
(set-buffer (find-buffer "*scratch*"))

(define carrier (completion-carrier))

(define (state-parts)
  (let ((value (%minibuffer-state)))
    (if value
        (list (vector-ref value 0) (vector-ref value 1))
        #f)))

(define (items-for input count)
  (let loop ((index 0) (acc '()))
    (if (= index count)
        (reverse acc)
        (loop (+ index 1)
              (cons (completion-item index
                                     (string-append input "-" (number->string index))
                                     ""
                                     (string-append "detail " (number->string index)))
                    acc)))))

(define (state-for input count)
  (let* ((items (items-for input count))
         (base (make-completion-state "Find: "
                                      (completion-static-provider items)
                                      "" #t)))
    (completion-state-replace-input base input -1 input)))

(define (draw state)
  (let ((session (completion-carrier-open carrier state)))
    (completion-carrier-render carrier state session)
    (%redisplay)
    session))

(define (mb-rect)
  (let ((rect (%window-rect (minibuffer-window))))
    (list (vector-ref rect 0) (vector-ref rect 1)
          (vector-ref rect 2) (vector-ref rect 3))))

;; Below the 0.8 threshold: single prompt line, full state preserved.
(define short-input (replicate "q" 50))
(define short-session (draw (state-for short-input 0)))
(check "short prompt height" 1 (minibuffer-height))
(check "short prompt row" (string-append "*/0    Find: " short-input)
       (%frame-row 24))
(check "short prompt state" (list "Find: " short-input) (state-parts))
(completion-carrier-close carrier short-session)
(check "short prompt close height" 1 (minibuffer-height))
(check "short prompt close content" "" (minibuffer-content))

;; Above the threshold with 70 chars: wraps into two prompt lines, 0 candidates.
(define wrap-input (replicate "q" 70))
(define wrap-session (draw (state-for wrap-input 0)))
(check "wrapped zero height" 2 (minibuffer-height))
(check "wrapped zero first row"
       (string-append "*/0    Find: " (replicate "q" 67))
       (%frame-row 23))
(check "wrapped zero second row" "qqq" (%frame-row 24))
(check "wrapped zero state" (list "Find: " wrap-input) (state-parts))
(check-cursor "wrapped zero cursor" 4 24)
(completion-carrier-close carrier wrap-session)
(check "wrapped zero close height" 1 (minibuffer-height))
(check "wrapped zero close content" "" (minibuffer-content))

;; Wide characters count as two display columns and never split mid-glyph.
(define wide-input (replicate "宽" 40))
(define wide-session (draw (state-for wide-input 0)))
(check "wide prompt height" 2 (minibuffer-height))
(check "wide prompt first row"
       (string-append "*/0    Find: " (replicate "宽" 33))
       (%frame-row 23))
(check "wide prompt second row" (replicate "宽" 7) (%frame-row 24))
(check "wide prompt state" (list "Find: " wide-input) (state-parts))
(check-cursor "wide prompt cursor" 15 24)
(completion-carrier-close carrier wide-session)

;; Wrapped prompt with many candidates keeps selection and margin scrolling.
(define long-input (replicate "r" 68))
(define long-base (state-for long-input 30))
(define long-state (completion-state-select long-base 25))
(define long-session (draw long-state))
(check "long wrapped height" 19 (minibuffer-height))
(check "long wrapped first candidate"
       #t (string-prefix? (string-append long-input "-11") (%frame-row 8)))
(check "long wrapped selected candidate"
       #t (string-prefix? (string-append long-input "-25") (%frame-row 22)))
(check-face "long wrapped selection face" 22 1 "completion-selection")
(check-face "long wrapped unselected face" 8 1 "default")
(check "long wrapped state"
       (list "Find: " (string-append long-input "-25"))
       (state-parts))
(check-cursor "long wrapped cursor" 5 7)
(completion-carrier-close carrier long-session)
(check "long wrapped close height" 1 (minibuffer-height))

;; Excess candidates on a short frame: scrolling keeps the selected item visible.
(%resize-frame! 80 6)
(define dense-input (replicate "q" 68))
(define dense-base (state-for dense-input 10))
(define dense-state (completion-state-select dense-base 7))
(define dense-session (draw dense-state))
(check "dense height clamps" 6 (minibuffer-height))
(check "dense first visible" #t
       (string-prefix? (string-append dense-input "-6") (%frame-row 3)))
(check "dense selected visible" #t
       (string-prefix? (string-append dense-input "-7") (%frame-row 4)))
(check-face "dense selected face" 4 1 "completion-selection")
(check "dense last visible" #t
       (string-prefix? (string-append dense-input "-9") (%frame-row 6)))

;; Zero candidate capacity keeps the selected state and recovers when height returns.
(%resize-frame! 80 2)
(completion-carrier-update carrier dense-state dense-session)
(%redisplay)
(check "zero capacity height" 2 (minibuffer-height))
(check "zero capacity state"
       (list "Find: " (string-append dense-input "-7"))
       (state-parts))
(%resize-frame! 80 24)
(completion-carrier-update carrier dense-state dense-session)
(%redisplay)
(check "recovered height" 19 (minibuffer-height))
(check "recovered selected row" #t
       (string-prefix? (string-append dense-input "-7") (%frame-row 15)))
(check-face "recovered selected face" 15 1 "completion-selection")
(completion-carrier-close carrier dense-session)

;; Right column ellipsis must stay inside the frame.
(define save-item (completion-item 0 "save-buffers-and-quit" "C-x C-c"
                                   (replicate "x" 100)))
(define save-base (make-completion-state
                   "M-x " (completion-static-provider (list save-item)) "" #t))
(define save-state (completion-state-select save-base 0))
(define save-session (draw save-state))
(check "right column row"
       (string-append "save-buffers-and-quit (C-x C-c)" (replicate " " 9)
                      "  " (replicate "x" 37) "…")
       (%frame-row 8))
(check "right column width" 80 (string-length (%frame-row 8)))
(completion-carrier-close carrier save-session)

;; Narrow frame clamps the left column so the right ellipsis stays visible.
(%resize-frame! 40 24)
(define narrow-item (completion-item 0 "x" (replicate "l" 50)
                                     (replicate "y" 80)))
(define narrow-base (make-completion-state
                     "M-x " (completion-static-provider (list narrow-item)) "" #t))
(define narrow-state (completion-state-select narrow-base 0))
(define narrow-left "x (")
(define narrow-label (string-append narrow-left (replicate "l" 50) ")"))
(define narrow-session (draw narrow-state))
(check "narrow right column row"
       (string-append (substring narrow-label 0 36) "…  …")
       (%frame-row 8))
(check "narrow right column width" 40 (string-length (%frame-row 8)))
(completion-carrier-close carrier narrow-session)
(%resize-frame! 80 24)

;; Rect reflects the session's real height after the configured limit changes.
(define five-base (state-for "" 5))
(define five-state (completion-state-select five-base 0))
(define five-session (draw five-state))
(check "rect session height" 18 (minibuffer-height))
(check "rect session minibuffer" (list 0 6 80 18) (mb-rect))
(check "rect session candidate area" (list 0 7 80 17)
       (completion-popup-rect five-state))
(set-completion-candidate-limit! 3)
(completion-carrier-update carrier five-state five-session)
(%redisplay)
(check "rect limit change keeps height" 18 (minibuffer-height))
(check "rect limit change keeps rect" (list 0 7 80 17)
       (completion-popup-rect five-state))
(completion-carrier-close carrier five-session)
(set-completion-candidate-limit! 17)

;; Zero candidates always report no candidate rect.
(define zero-state (state-for "" 0))
(check "zero rect before render" #f (completion-popup-rect zero-state))
(define zero-session (draw zero-state))
(check "zero rect after render" #f (completion-popup-rect zero-state))
(check "zero height" 1 (minibuffer-height))
(completion-carrier-close carrier zero-session)
