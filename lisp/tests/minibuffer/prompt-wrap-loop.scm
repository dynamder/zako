;;; Prompt-line wrapping applies in the minibuffer loop before any candidate list.

(test-start "minibuffer-prompt-wrap-loop")
(%resize-frame! 80 24)
(set-minibuffer-height! 1)
(set-completion-popup-position! 'below-prompt)
(set-completion-candidate-limit! 17)
(set-buffer (find-buffer "*scratch*"))

(define (state-parts)
  (let ((value (%minibuffer-state)))
    (if value
        (list (vector-ref value 0) (vector-ref value 1))
        #f)))

(define (cursor-parts)
  (let ((cursor (%frame-cursor)))
    (if cursor
        (list (vector-ref cursor 0) (vector-ref cursor 1))
        #f)))

(define previous-next-event %next-event)

;; Ordinary read-from-minibuffer wraps once the line overflows and shrinks back.
(define long-input (replicate "q" 80))
(define shrink-events
  (append (map (lambda (_) (vector "key" "Backspace" "press")) '(0 1 2 3 4 5))
          (list (vector "key" "Enter" "press"))))
(define shrink-captures (box '()))
(define shrink-index (box 0))
(set! %next-event
  (lambda ()
    (let ((index (unbox shrink-index)))
      (set-box! shrink-index (+ index 1))
      (set-box! shrink-captures
                (append (unbox shrink-captures)
                        (list (list (state-parts)
                                    (minibuffer-height)
                                    (%frame-row 23)
                                    (%frame-row 24)
                                    (cursor-parts)))))
      (if (< index (length shrink-events))
          (list-ref shrink-events index)
          (vector "quit")))))
(define shrink-result (read-from-minibuffer "Name: " long-input))
(set! %next-event previous-next-event)
(define shrink-log (unbox shrink-captures))
(check "ordinary shrink result" (replicate "q" 74) shrink-result)
(check "ordinary capture count" 7 (length shrink-log))
(define initial (list-ref shrink-log 0))
(check "ordinary initial state" (list "Name: " long-input) (list-ref initial 0))
(check "ordinary initial height" 2 (list-ref initial 1))
(check "ordinary initial first row"
       (string-append "Name: " (replicate "q" 74))
       (list-ref initial 2))
(check "ordinary initial second row" (replicate "q" 6) (list-ref initial 3))
(check "ordinary initial cursor" (list 7 24) (list-ref initial 4))
(define wrapped-still (list-ref shrink-log 5))
(check "ordinary still wraps after five deletes"
       (list "Name: " (replicate "q" 75)) (list-ref wrapped-still 0))
(check "ordinary still wraps height" 2 (list-ref wrapped-still 1))
(check "ordinary still wraps second row" "q" (list-ref wrapped-still 3))
(define shrunk (list-ref shrink-log 6))
(check "ordinary shrunk state" (list "Name: " (replicate "q" 74))
       (list-ref shrunk 0))
(check "ordinary shrunk height" 1 (list-ref shrunk 1))
(check "ordinary shrunk single row"
       (string-append "Name: " (replicate "q" 74))
       (list-ref shrunk 3))
(check "ordinary finish height" 1 (minibuffer-height))
(check "ordinary finish inactive" #f (state-parts))

;; completing-read wraps before the candidate list opens, then grows for candidates.
(define provider
  (lambda (input)
    (list (completion-item (string-append input "-a")
                           (string-append input "-a") "" "detail a")
          (completion-item (string-append input "-b")
                           (string-append input "-b") "" "detail b"))))
(define pick-events
  (list (vector "key" "Down" "press")
        (vector "key" "C-g" "press")))
(define pick-captures (box '()))
(define pick-index (box 0))
(set! %next-event
  (lambda ()
    (let ((index (unbox pick-index)))
      (set-box! pick-index (+ index 1))
      (set-box! pick-captures
                (append (unbox pick-captures)
                        (list (list (state-parts)
                                    (minibuffer-height)
                                    (%frame-row 23)
                                    (%frame-row 24)
                                    (%frame-row 6)
                                    (%frame-row 7)
                                    (%frame-row 8)
                                    (cursor-parts)))))
      (if (< index (length pick-events))
          (list-ref pick-events index)
          (vector "quit")))))
(define pick-result
  (with-handler (lambda (error) (list 'error (value->string error)))
                (completing-read-provider "Pick: " long-input provider)))
(set! %next-event previous-next-event)
(define pick-log (unbox pick-captures))
(check "completing cancel error" 'error (car pick-result))
(check "completing capture count" 2 (length pick-log))
(define before-open (list-ref pick-log 0))
(check "pre-open state" (list "Pick: " long-input) (list-ref before-open 0))
(check "pre-open height" 2 (list-ref before-open 1))
(check "pre-open first row"
       (string-append "Pick: " (replicate "q" 74))
       (list-ref before-open 2))
(check "pre-open second row" (replicate "q" 6) (list-ref before-open 3))
(check "pre-open cursor" (list 7 24) (list-ref before-open 7))
(define opened (list-ref pick-log 1))
(check "opened state"
       (list "Pick: " (string-append long-input "-a"))
       (list-ref opened 0))
(check "opened height" 19 (list-ref opened 1))
(check "opened prompt row length" 80 (string-length (list-ref opened 4)))
(check "opened prompt row prefix" #t
       (string-prefix? "1/2    Pick: qqqq" (list-ref opened 4)))
(check "opened second prompt row" "qqqqqqqqqqqqq-a" (list-ref opened 5))
(check "opened selected candidate row" #t
       (string-prefix? (replicate "q" 70) (list-ref opened 6)))
(check "opened selected candidate width" 80
       (string-length (list-ref opened 6)))
(check "opened cursor" (list 16 7) (list-ref opened 7))
(check "completing finish height" 1 (minibuffer-height))
(check "completing finish inactive" #f (state-parts))
