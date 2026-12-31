;;; Multi-line prompt state reading through the minibuffer overlay.

(test-start "minibuffer-prompt-wrap-state")
(%resize-frame! 80 24)
(set-minibuffer-height! 1)
(set-minibuffer-active! #f)

(define buffer (minibuffer-buffer))

(define (state-parts)
  (let ((value (%minibuffer-state)))
    (if value
        (list (vector-ref value 0) (vector-ref value 1))
        #f)))

;; prompt wraps internally: the wrap newline is dropped, candidates are excluded.
(set-minibuffer-content! "1/1    LongPrompt\nRest: input\ncandidate")
(%overlay-add buffer 0 29 "minibuffer")
(%overlay-add buffer 7 24 "minibuffer-prompt")
(set-minibuffer-active! #t)
(check "wrapped prompt state"
       (list "LongPromptRest: " "input")
       (state-parts))

;; prompt line end coincidence: prompt ends at the wrap boundary.
(set-minibuffer-content! "*/0    Find: \nq")
(%overlay-add buffer 0 15 "minibuffer")
(%overlay-add buffer 7 13 "minibuffer-prompt")
(set-minibuffer-active! #t)
(check "prompt boundary state" (list "Find: " "q") (state-parts))

;; empty prompt spanning wrapped input lines.
(set-minibuffer-content! "*/0    \nqqq")
(%overlay-add buffer 0 11 "minibuffer")
(%overlay-add buffer 7 7 "minibuffer-prompt")
(set-minibuffer-active! #t)
(check "empty prompt wrapped state" (list "" "qqq") (state-parts))

(set-minibuffer-content! "")
(set-minibuffer-active! #f)
(check "inactive state" #f (state-parts))
