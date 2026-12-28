;;; The default completion carrier is an in-place floating popup.

(test-start "float-popup")
(set-completion-popup-position! 'at-point)
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "hello world")
(goto-char 3)
(define content-buffer (current-buffer))
(define content-point (point))
(%session-focus-buffer! content-buffer)
(define original-window (selected-window))
(define carrier (completion-carrier))
(check "default carrier is popup" completion-popup-carrier carrier)

(define items (completion-items-from-strings '("alpha" "beta" "gamma")))
(define state (completion-state-select
               (make-completion-state
                "Pick: " (completion-static-provider items) "" #t)
               1))
(define session (completion-carrier-open carrier state))
(check "popup keeps focus" original-window (selected-window))
(check "popup keeps buffer" content-buffer (current-buffer))
(check "popup keeps point" content-point (point))
(check "popup does not split" 1 (length (window-list)))
(completion-carrier-render carrier state session)
(define list-buffer (find-buffer "*Completions*"))
(check "popup buffer exists" #t (if list-buffer #t #f))
(check "popup buffer locked" 'locked (buffer-edit-mode list-buffer))
(check "popup buffer text" "alpha\nbeta\ngamma" (%buffer-text list-buffer))
(%redisplay)
(define snapshot (%frame-snapshot))
(check "snapshot shows popup float" #t
       (string-contains? snapshot "float 1 4:2 40x3 z 100 \"*Completions*\""))
(check "snapshot keeps tiled window" #t
       (string-contains? snapshot "window 1 1:1 80x23 selected"))

(check "popup rows show candidates" #t
       (and (string-prefix? "   alpha" (%frame-row 2))
            (string-prefix? "   beta" (%frame-row 3))
            (string-prefix? "   gamma" (%frame-row 4))))
(check-face "popup selection highlight" 3 4 "completion-selection")
(check-face "popup unselected row" 2 4 "default")

(completion-carrier-close carrier session)
(check "popup close restores layout" 1 (length (window-list)))
(check "popup close keeps selected window" original-window (selected-window))
(check "popup close restores buffer" content-buffer (current-buffer))
(check "popup close restores point" content-point (point))
(check "popup close keeps content" "hello world" (buffer-text content-buffer))
(check "popup close removes buffer" #f (find-buffer "*Completions*"))
(check "popup close removes layer" #f (string-contains? (%frame-snapshot) "float "))

(define many (map (lambda (index) (string-append "item" (number->string index)))
                  (list 0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19
                        20 21 22 23 24 25 26 27 28 29)))
(define many-state (make-completion-state
                    "Many: " (completion-static-provider many) "" #t))
(define selected-state (completion-state-select many-state 20))
(define many-session (completion-carrier-open carrier selected-state))
(completion-carrier-render carrier selected-state many-session)
(%redisplay)
(check "popup scrolls to selection" #t
       (string-prefix? "   item13" (%frame-row 2)))
(check-face "scrolled popup highlight" 9 4 "completion-selection")
(check-face "scrolled popup top plain" 2 4 "default")
(completion-carrier-update carrier (completion-state-select many-state 0)
                           many-session)
(%redisplay)
(check "popup scrolls back to top" #t
       (string-prefix? "   item0" (%frame-row 2)))
(check-face "popup top highlight after scroll" 2 4 "completion-selection")
(check-face "popup old bottom cleared" 9 4 "default")
(completion-carrier-close carrier many-session)
(check "scrolled popup closed" #f (find-buffer "*Completions*"))
(check "scrolled popup layout restored" 1 (length (window-list)))

(set-completion-carrier! completion-list-carrier)
(check "split carrier active" completion-list-carrier (completion-carrier))
(define split-session (completion-carrier-open (completion-carrier) state))
(completion-carrier-render (completion-carrier) state split-session)
(check "split carrier splits" 2 (length (window-list)))
(check "split carrier renders" "alpha\nbeta\ngamma"
       (%buffer-text (find-buffer "*Completions*")))
(completion-carrier-close (completion-carrier) split-session)
(check "split carrier closes cleanly" 1 (length (window-list)))
(check "split carrier removes buffer" #f (find-buffer "*Completions*"))
(check "split carrier restores focus" original-window (selected-window))
(set-completion-carrier! completion-popup-carrier)
