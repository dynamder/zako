;;; The default *Completions* carrier is locked, highlights selection, scrolls
;;; and restores the original buffer, point and window layout on close.

(test-start "list-buffer")
(set-completion-carrier! completion-list-carrier)
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "hello world")
(goto-char 3)
(define content-buffer (current-buffer))
(define content-point (point))
(%session-focus-buffer! content-buffer)
(define original-window (selected-window))

(define items (completion-items-from-strings '("alpha" "beta" "gamma")))
(define state (completion-state-select
               (make-completion-state
                "Pick: " (completion-static-provider items) "" #t)
               1))
(define carrier (completion-carrier))
(define session (completion-carrier-open carrier state))

(check "selected window keeps focus" original-window (selected-window))
(check "current buffer unchanged" content-buffer (current-buffer))
(check "point unchanged while open" content-point (point))
(check "split creates second window" 2 (length (window-list)))
(define list-window
  (find-first (lambda (window)
                (string=? (buffer-name (window-buffer window)) "*Completions*"))
              (window-list)))
(check "list window exists" #t (if list-window #t #f))
(check "list window is not selected" #t (if (not (= list-window (selected-window))) #t #f))

(completion-carrier-render carrier state session)
(define list-buffer (find-buffer "*Completions*"))
(check "list buffer exists" #t (if list-buffer #t #f))
(check "list buffer is locked" 'locked (buffer-edit-mode list-buffer))
(check "list buffer text" "alpha\nbeta\ngamma" (%buffer-text list-buffer))
(check "list line 2" "beta" (%buffer-line-text list-buffer 1))

(%redisplay)
(define list-rect (%window-rect list-window))
(check-face "selected row highlight"
            (+ (vector-ref list-rect 1) 1 1)
            (+ (vector-ref list-rect 0) 1)
            "completion-selection")
(check-face "unselected row default"
            (+ (vector-ref list-rect 1) 1)
            (+ (vector-ref list-rect 0) 1)
            "default")

(completion-carrier-close carrier session)
(check "window layout restored" 1 (length (window-list)))
(check "selected window restored" original-window (selected-window))
(check "buffer restored" content-buffer (current-buffer))
(check "point restored" content-point (point))
(check "content buffer intact" "hello world" (buffer-text content-buffer))
(check "list buffer removed" #f (find-buffer "*Completions*"))

(define many (map (lambda (index) (string-append "item" (number->string index)))
                  (list 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19
                        20 21 22 23 24 25 26 27 28 29)))
(define many-state (make-completion-state
                    "Many: " (completion-static-provider many) "" #t))
(define selected-state (completion-state-select many-state 20))
(define many-session (completion-carrier-open carrier selected-state))
(completion-carrier-render carrier selected-state many-session)
(define many-buffer (find-buffer "*Completions*"))
(define many-window
  (find-first (lambda (window)
                (string=? (buffer-name (window-buffer window)) "*Completions*"))
              (window-list)))
(define height (%window-body-height many-window))
(define expected-offset (+ (- 20 height) 1))
(check "selection scrolls list"
       (vector-ref (%buffer-line-bounds many-buffer expected-offset) 0)
       (%window-start many-window))
(check-face "scrolled selection highlight"
            (+ (vector-ref (%window-rect many-window) 1) 1 (- 20 expected-offset))
            (+ (vector-ref (%window-rect many-window) 0) 1)
            "completion-selection")
(completion-carrier-update carrier (completion-state-select many-state 0)
                           many-session)
(check "selection above viewport scrolls back"
       (vector-ref (%buffer-line-bounds many-buffer 0) 0)
       (%window-start many-window))
(completion-carrier-close carrier many-session)
(check "second close restores layout" 1 (length (window-list)))
(check "second close removes buffer" #f (find-buffer "*Completions*"))

(define calls (box '()))
(define fake-carrier
  (make-completion-carrier
   (lambda (state)
     (set-box! calls (append (unbox calls) '(open)))
     'fake-session)
   (lambda (state fake-session)
     (set-box! calls (append (unbox calls) '(render)))
     #t)
   (lambda (state fake-session)
     (set-box! calls (append (unbox calls) '(update)))
     #t)
   (lambda (fake-session)
     (set-box! calls (append (unbox calls) '(close)))
     #t)))
(define previous-carrier (set-completion-carrier! fake-carrier))
(check "carrier is swappable" fake-carrier (completion-carrier))
(define fake-session (completion-carrier-open (completion-carrier) state))
(completion-carrier-render (completion-carrier) state fake-session)
(completion-carrier-update (completion-carrier) state fake-session)
(completion-carrier-close (completion-carrier) fake-session)
(check "carrier interface stages" '(open render update close) (unbox calls))
(set-completion-carrier! previous-carrier)

(define existing (get-buffer-create "*Completions*"))
(define existing-session (completion-carrier-open carrier state))
(completion-carrier-render carrier state existing-session)
(check "pre-existing list buffer forces a second buffer" #t
       (if (find-buffer "*Completions*<2>") #t #f))
(completion-carrier-close carrier existing-session)
(check "pre-existing list buffer is preserved" existing
       (find-buffer "*Completions*"))
(check "carrier-owned second list buffer is removed" #f
       (find-buffer "*Completions*<2>"))
(check "window layout restored with pre-existing list buffer" 1
       (length (window-list)))
(kill-buffer-object existing)

