;;; The minibuffer is a real bottom window showing its own buffer.

(test-start "minibuffer-window")
(set-buffer (find-buffer "*scratch*"))
(refresh-modelines)
(define (rect-of window)
  (let ((rect (%window-rect window)))
    (list (vector-ref rect 0)
          (vector-ref rect 1)
          (vector-ref rect 2)
          (vector-ref rect 3))))
(define tiled (selected-window))
(define mbw (minibuffer-window))

(check "default height" 1 (minibuffer-height))
(check "default tiled rect" (list 0 0 80 23) (rect-of tiled))
(check "default minibuffer rect" (list 0 23 80 1) (rect-of mbw))
(check "minibuffer not in window-list" #f (member mbw (window-list)))
(check "minibuffer buffer" "*minibuffer*" (buffer-name (window-buffer mbw)))
(check "minibuffer buffer hidden" #f (member "*minibuffer*" (buffer-names)))

(define sel-error
  (with-handler (lambda (error) (value->string error))
                (%select-window! mbw)))
(check "minibuffer not selectable" #t
       (string-contains? sel-error "minibuffer window cannot be selected"))
(define del-error
  (with-handler (lambda (error) (value->string error))
                (%delete-window mbw)))
(check "minibuffer not deletable" #t
       (string-contains? del-error "minibuffer window cannot be deleted"))
(define height-error
  (with-handler (lambda (error) (value->string error))
                (%set-minibuffer-height! 0)))
(check "zero height refused" #t (string-contains? height-error "minibuffer height"))
(define tall-error
  (with-handler (lambda (error) (value->string error))
                (%set-minibuffer-height! 99)))
(check "oversize height refused" #t (string-contains? tall-error "minibuffer height"))

(define float-buffer (get-buffer-create "minibuffer-float"))
(%buffer-set-text! float-buffer "float\n")
(define float (float-window-open! float-buffer 0 12 10 5 1))

(set-minibuffer-height! 3)
(refresh-modelines)
(check "height set" 3 (minibuffer-height))
(check "tiled shrunk" (list 0 0 80 21) (rect-of tiled))
(check "minibuffer rect grows" (list 0 21 80 3) (rect-of mbw))

(%set-minibuffer! #t "M-x " "ab")
(check "prompt top row" "M-x ab" (%frame-row 22))
(check "candidate row empty" "" (%frame-row 23))
(check "bottom row empty" "" (%frame-row 24))
(check "prompt face" "minibuffer-prompt" (%frame-face 22 1))
(check "input face" "minibuffer" (%frame-face 22 5))
(define cursor (%frame-cursor))
(check "cursor on prompt row" (list 7 22)
       (list (vector-ref cursor 0) (vector-ref cursor 1)))
(check "prompt stays on top" "M-x ab" (buffer-text (window-buffer mbw)))

(set-minibuffer-height! 8)
(check "tiled shrinks further" (list 0 0 80 16) (rect-of tiled))
(check "minibuffer tall rect" (list 0 16 80 8) (rect-of mbw))
(check "floating clamped above minibuffer" (list 0 11 10 5)
       (float-window-rect float))
(check "floating rect above minibuffer bottom" #t
       (<= (+ (vector-ref (%window-rect float) 1)
              (vector-ref (%window-rect float) 3))
           16))
(set-minibuffer-content! "typed")
(check "content readback" "typed" (minibuffer-content))
(check-minibuffer "content drives state" "typed")
(set-minibuffer-content! "")
(check "empty content clears" "" (minibuffer-content))
(check "inactive after clear" #f (%minibuffer-state))

(set-minibuffer-height! 1)
(float-window-close! float)
(kill-buffer-object float-buffer)
(check "tiled restored" (list 0 0 80 23) (rect-of tiled))
(check "minibuffer restored" (list 0 23 80 1) (rect-of mbw))
