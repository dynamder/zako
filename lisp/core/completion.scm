;;; completion.scm --- shared completion providers, interaction state and candidate list carrier.

(require "util.scm")
(require "messages.scm")
(require "faces.scm")
(require "buffer.scm")
(require "window.scm")
(require "float.scm")

(define (completion-item value label kind detail)
  (vector value label kind detail))

(define (completion-item-value item) (vector-ref item 0))
(define (completion-item-label item) (vector-ref item 1))
(define (completion-item-kind item) (vector-ref item 2))
(define (completion-item-detail item) (vector-ref item 3))

(define (completion-item-display item)
  (let ((label (completion-item-label item))
        (kind (completion-item-kind item))
        (detail (completion-item-detail item)))
    (string-append label
                   (if (string=? kind "") "" (string-append "  " kind))
                   (if (string=? detail "") "" (string-append "  " detail)))))

(define (completion-item-normalize candidate)
  (cond
    ((string? candidate)
     (completion-item candidate candidate "" ""))
    ((vector? candidate) candidate)
    (else
     (let ((text (value->string candidate)))
       (completion-item text text "" "")))))

(define (completion-items-from-strings strings)
  (map (lambda (text) (completion-item text text "" "")) strings))

(define (completion-coerce-items candidates)
  (map completion-item-normalize candidates))

(define (completion-static-provider candidates)
  (let ((items (completion-coerce-items candidates)))
    (lambda (input) items)))

(define (completion-provider-items provider input)
  (if (procedure? provider)
      (completion-coerce-items (provider input))
      (completion-coerce-items provider)))

(define (completion-prefix-filter items text)
  (if (string=? text "")
      items
      (filter (lambda (item)
                (string-prefix? text (completion-item-label item)))
              items)))

(define (completion-string-contains? text needle)
  (let ((needle-length (string-length needle))
        (text-length (string-length text)))
    (cond
      ((= needle-length 0) #t)
      ((> needle-length text-length) #f)
      (else
       (let loop ((index 0))
         (cond
           ((> index (- text-length needle-length)) #f)
           ((string=? (substring text index (+ index needle-length)) needle) #t)
           (else (loop (+ index 1)))))))))

(define (completion-substring-filter items text)
  (if (string=? text "")
      items
      (filter (lambda (item)
                (completion-string-contains? (completion-item-label item) text))
              items)))

(define (completion-filter items text)
  (let ((prefix-matches (completion-prefix-filter items text)))
    (if (or (string=? text "") (not (null? prefix-matches)))
        prefix-matches
        (completion-substring-filter items text))))

(define (completion-common-prefix items)
  (common-prefix (map completion-item-label items)))

(define (completion-dedupe-by-label items)
  (let loop ((items items) (seen '()) (acc '()))
    (cond
      ((null? items) (reverse acc))
      ((member (completion-item-label (car items)) seen)
       (loop (cdr items) seen acc))
      (else
       (loop (cdr items)
             (cons (completion-item-label (car items)) seen)
             (cons (car items) acc))))))

;; State vector: prompt provider input items selected history-index draft completing?
(define (make-completion-state prompt provider input completing?)
  (let ((base (vector prompt provider input '() -1 -1 input completing?)))
    (completion-state-replace-input base input -1 input)))

(define (completion-state-prompt state) (vector-ref state 0))
(define (completion-state-provider state) (vector-ref state 1))
(define (completion-state-input state) (vector-ref state 2))
(define (completion-state-items state) (vector-ref state 3))
(define (completion-state-selected state) (vector-ref state 4))
(define (completion-state-history-index state) (vector-ref state 5))
(define (completion-state-draft state) (vector-ref state 6))
(define (completion-state-completing? state) (vector-ref state 7))

(define (completion-state-replace-input state input history-index draft)
  (let* ((provider (completion-state-provider state))
         (completing? (completion-state-completing? state))
         (items
          (if completing?
              (completion-filter (completion-provider-items provider input) input)
              '())))
    (vector (completion-state-prompt state)
            provider
            input
            items
            -1
            history-index
            draft
            completing?)))

(define (completion-state-select state index)
  (let ((items (completion-state-items state)))
    (if (or (< index 0) (>= index (length items)))
        state
        (let ((item (list-ref items index)))
          (vector (completion-state-prompt state)
                  (completion-state-provider state)
                  (completion-item-label item)
                  items
                  index
                  -1
                  (completion-state-draft state)
                  (completion-state-completing? state))))))

(define (completion-state-cycle state delta)
  (let ((items (completion-state-items state)))
    (let ((total (length items)))
      (if (= total 0)
          state
          (let* ((selected (completion-state-selected state))
                 (index
                  (if (< selected 0)
                      (if (< delta 0) (- total 1) 0)
                      (modulo (+ selected delta) total))))
            (completion-state-select state index))))))

(define (completion-state-selected-item state)
  (let ((items (completion-state-items state))
        (selected (completion-state-selected state)))
    (if (and (>= selected 0) (< selected (length items)))
        (list-ref items selected)
        #f)))

(define (completion-accept-value state)
  (let ((item (completion-state-selected-item state)))
    (if item
        (completion-item-value item)
        (completion-state-input state))))

(define (completion-accept-text state)
  (let ((item (completion-state-selected-item state)))
    (if item
        (completion-item-label item)
        (completion-state-input state))))

(define *minibuffer-histories* '())

(define (minibuffer-history prompt)
  (alist-get prompt *minibuffer-histories* '()))

(define (minibuffer-record-history! prompt text)
  (if (string=? text "")
      #f
      (let ((existing (minibuffer-history prompt)))
        (if (and (not (null? existing))
                 (string=? (car existing) text))
            existing
            (begin
              (set! *minibuffer-histories*
                    (alist-set prompt (cons text existing) *minibuffer-histories*))
              (cons text existing))))))

(define (minibuffer-clear-history! prompt)
  (set! *minibuffer-histories*
        (alist-remove prompt *minibuffer-histories*))
  #t)

(define (completion-state-history-older state)
  (let* ((prompt (completion-state-prompt state))
         (history (minibuffer-history prompt))
         (index (completion-state-history-index state))
         (next-index (+ index 1)))
    (if (or (null? history) (>= next-index (length history)))
        state
        (let ((draft (if (= index -1)
                         (completion-state-input state)
                         (completion-state-draft state)))
              (text (list-ref history next-index)))
          (completion-state-replace-input state text next-index draft)))))

(define (completion-state-history-newer state)
  (let* ((prompt (completion-state-prompt state))
         (history (minibuffer-history prompt))
         (index (completion-state-history-index state)))
    (cond
      ((< index 0) state)
      ((= index 0)
       (let ((draft (completion-state-draft state)))
         (completion-state-replace-input state draft -1 draft)))
      (else
       (completion-state-replace-input
        state
        (list-ref history (- index 1))
        (- index 1)
        (completion-state-draft state))))))

(define (completion-result status state message)
  (vector status state message))

(define (completion-result-status result) (vector-ref result 0))
(define (completion-result-state result) (vector-ref result 1))
(define (completion-result-message result) (vector-ref result 2))

(define (completion-tab state)
  (cond
    ((not (completion-state-completing? state))
     (completion-result 'continue state ""))
    ((null? (completion-state-items state))
     (completion-result 'message state "No match"))
    ((>= (completion-state-selected state) 0)
     (completion-result 'show (completion-state-cycle state 1) ""))
    (else
     (let* ((items (completion-state-items state))
            (labels (map completion-item-label items))
            (prefix (common-prefix labels))
            (input (completion-state-input state)))
       (cond
         ((= (length items) 1)
          (let ((label (car labels)))
            (completion-result 'continue
                               (completion-state-replace-input state label -1 label)
                               "")))
         ((> (string-length prefix) (string-length input))
          (completion-result 'show
                             (completion-state-replace-input state prefix -1 prefix)
                             ""))
         (else
          (completion-result 'show
                             (completion-state-cycle state 1)
                             "Incomplete")))))))

(define (completion-handle-key state key)
  (cond
    ((or (string=? key "C-g") (string=? key "Esc"))
     (completion-result 'cancel state ""))
    ((string=? key "Enter")
     (completion-result 'accept state ""))
    ((or (string=? key "Up") (string=? key "C-p"))
     (if (null? (completion-state-items state))
         (completion-result 'continue (completion-state-history-older state) "")
         (completion-result 'show (completion-state-cycle state -1) "")))
    ((or (string=? key "Down") (string=? key "C-n"))
     (if (null? (completion-state-items state))
         (completion-result 'continue (completion-state-history-newer state) "")
         (completion-result 'show (completion-state-cycle state 1) "")))
    ((string=? key "M-p")
     (completion-result 'continue (completion-state-history-older state) ""))
    ((string=? key "M-n")
     (completion-result 'continue (completion-state-history-newer state) ""))
    ((string=? key "Tab")
     (completion-tab state))
    ((string=? key "S-Tab")
     (cond
       ((not (completion-state-completing? state))
        (completion-result 'continue state ""))
       ((null? (completion-state-items state))
        (completion-result 'message state "No match"))
       (else
        (completion-result 'show (completion-state-cycle state -1) ""))))
    ((string=? key "Backspace")
     (let ((text (%string-drop-last (completion-state-input state))))
       (completion-result 'continue
                          (completion-state-replace-input state text -1 text)
                          "")))
    (else
     (let ((character (%key-char key)))
       (if (string=? character "")
           (completion-result 'continue state "")
           (let ((text (string-append (completion-state-input state) character)))
             (completion-result 'continue
                                (completion-state-replace-input state text -1 text)
                                "")))))))

;; --- candidate list carrier ------------------------------------------------

(define (make-completion-carrier open render update close)
  (vector open render update close))

(define (completion-carrier-open carrier state)
  ((vector-ref carrier 0) state))

(define (completion-carrier-render carrier state session)
  ((vector-ref carrier 1) state session))

(define (completion-carrier-update carrier state session)
  ((vector-ref carrier 2) state session))

(define (completion-carrier-close carrier session)
  ((vector-ref carrier 3) session))

(define *completion-carrier* (box #f))

(define (completion-carrier)
  (unbox *completion-carrier*))

(define (set-completion-carrier! carrier)
  (set-box! *completion-carrier* carrier)
  carrier)

(define completion-list-buffer-name "*Completions*")
(define completion-selection-face "completion-selection")
(%define-face completion-selection-face "black" "light-blue" #f #f #f #f)

(define (completion-list-scroll-offset offset selected total height)
  (let* ((height (max 1 height))
         (max-offset (max 0 (- total height)))
         (clamped (min (max offset 0) max-offset)))
    (if (and (>= selected 0) (< selected total))
        (cond
          ((< selected clamped) selected)
          ((>= selected (+ clamped height)) (- selected height -1))
          (else clamped))
        clamped)))

(define (completion-list-text state)
  (let ((items (completion-state-items state)))
    (if (null? items)
        "No matches"
        (string-join (map completion-item-display items) "\n"))))

(define (completion-list-line-start buffer line)
  (let ((bounds (%buffer-line-bounds buffer line)))
    (vector-ref bounds 0)))

(define (completion-list-line-end buffer line)
  (let ((bounds (%buffer-line-bounds buffer line)))
    (vector-ref bounds 1)))

(define (completion-list-open state)
  (let* ((saved-window (selected-window))
         (saved-buffer (current-buffer))
         (saved-point (point))
         (buffer (get-buffer-create completion-list-buffer-name))
         (split (%split-window saved-window #f)))
    (cond
      ((> split 0)
       (%set-window-buffer! split buffer)
       (%select-window! saved-window)
       (vector buffer split #t saved-window saved-buffer saved-point
               #f #f 0 0 #f))
      (else
       (let ((other (find-first (lambda (window)
                                  (not (= window saved-window)))
                                (window-list))))
         (if other
             (let ((old-buffer (%window-buffer other))
                   (old-start (%window-start other)))
               (%set-window-buffer! other buffer)
               (vector buffer other #f saved-window saved-buffer saved-point
                       other old-buffer old-start 0 #f))
             (vector buffer #f #f saved-window saved-buffer saved-point
                     #f #f 0 0 #f)))))))

(define (completion-list-render-buffer state buffer window offset)
  (let* ((items (completion-state-items state))
         (total (length items))
         (selected (completion-state-selected state))
         (height (if window (max 1 (%window-body-height window)) 1))
         (next-offset (completion-list-scroll-offset offset selected total height)))
    (set-buffer-edit-mode! buffer 'writable)
    (%buffer-set-text! buffer (completion-list-text state))
    (set-buffer-modified! buffer #f)
    (set-buffer-edit-mode! buffer 'locked)
    (if window
        (%set-window-start! window (completion-list-line-start buffer next-offset))
        #f)
    (let ((overlay
           (if (and (>= selected 0) (< selected total))
               (%overlay-add buffer
                             (completion-list-line-start buffer selected)
                             (completion-list-line-end buffer selected)
                             completion-selection-face)
               #f)))
      (vector next-offset overlay))))

(define (completion-list-draw state session)
  (let* ((buffer (vector-ref session 0))
         (window (vector-ref session 1))
         (result (completion-list-render-buffer
                  state buffer window (vector-ref session 9))))
    (vector-set! session 9 (vector-ref result 0))
    (vector-set! session 10 (vector-ref result 1))
    #t))

(define (completion-list-render state session)
  (completion-list-draw state session))

(define (completion-list-update state session)
  (completion-list-draw state session))

(define (completion-list-close session)
  (let* ((buffer (vector-ref session 0))
         (window (vector-ref session 1))
         (created-window (vector-ref session 2))
         (saved-window (vector-ref session 3))
         (saved-buffer (vector-ref session 4))
         (saved-point (vector-ref session 5))
         (replaced-window (vector-ref session 6))
         (replaced-buffer (vector-ref session 7))
         (replaced-start (vector-ref session 8)))
    (if (and replaced-window replaced-buffer
             (member replaced-window (window-list)))
        (begin
          (%set-window-buffer! replaced-window replaced-buffer)
          (%set-window-start! replaced-window replaced-start))
        #f)
    (if (and created-window window
             (member window (window-list))
             (> (length (window-list)) 1))
        (%delete-window window)
        #f)
    (cond
      ((member saved-window (window-list))
       (%select-window! saved-window))
      ((not (null? (window-list)))
       (%select-window! (car (window-list))))
      (else #f))
    (if saved-buffer
        (begin
          (set-buffer saved-buffer)
          (goto-char saved-point))
        #f)
    (if (and buffer (member buffer (buffer-list)))
        (kill-buffer-object buffer)
        #f)
    (vector-set! session 1 #f)
    #t))

(define completion-popup-z 100)
(define completion-popup-width 40)
(define completion-popup-max-height 8)

(define (completion-popup-clamp value low high)
  (if (> high low)
      (min (max value low) high)
      low))

(define (completion-popup-rect state)
  (let* ((size (%frame-size))
         (frame-width (vector-ref size 0))
         (frame-height (max 1 (- (vector-ref size 1) 1)))
         (total (length (completion-state-items state)))
         (width (max 1 (min completion-popup-width frame-width)))
         (height (max 1 (min (max 1 total) completion-popup-max-height frame-height)))
         (window (selected-window))
         (rect (%window-rect window))
         (window-x (vector-ref rect 0))
         (window-y (vector-ref rect 1))
         (body-height (max 1 (%window-body-height window)))
         (buffer (%window-buffer window))
         (position (%buffer-point buffer))
         (start (%window-start window))
         (row (completion-popup-clamp
               (- (%buffer-char-line buffer position)
                  (%buffer-char-line buffer start))
               0 (- body-height 1)))
         (point-row (+ window-y row))
         (point-col (+ window-x (%buffer-display-col buffer position)))
         (below (+ point-row 1))
         (y (if (<= (+ below height) frame-height)
                below
                (- point-row height)))
         (x (completion-popup-clamp point-col 0 (- frame-width width)))
         (clamped-y (completion-popup-clamp y 0 (- frame-height height))))
    (list x clamped-y width height)))

(define (completion-popup-open state)
  (let* ((saved-window (selected-window))
         (saved-buffer (current-buffer))
         (saved-point (point))
         (buffer (get-buffer-create completion-list-buffer-name))
         (rect (completion-popup-rect state))
         (window (%float-window-open! buffer
                                      (list-ref rect 0)
                                      (list-ref rect 1)
                                      (list-ref rect 2)
                                      (list-ref rect 3)
                                      completion-popup-z)))
    (vector buffer window saved-window saved-buffer saved-point 0 #f)))

(define (completion-popup-draw state session)
  (let* ((buffer (vector-ref session 0))
         (window (vector-ref session 1))
         (rect (completion-popup-rect state)))
    (%float-window-move! window
                         (list-ref rect 0)
                         (list-ref rect 1)
                         (list-ref rect 2)
                         (list-ref rect 3))
    (let ((result (completion-list-render-buffer
                   state buffer window (vector-ref session 5))))
      (vector-set! session 5 (vector-ref result 0))
      (vector-set! session 6 (vector-ref result 1))
      #t)))

(define (completion-popup-render state session)
  (completion-popup-draw state session))

(define (completion-popup-update state session)
  (completion-popup-draw state session))

(define (completion-popup-close session)
  (let* ((buffer (vector-ref session 0))
         (window (vector-ref session 1))
         (saved-buffer (vector-ref session 3))
         (saved-point (vector-ref session 4)))
    (if window
        (%float-window-close! window)
        #f)
    (if saved-buffer
        (begin
          (if (= saved-buffer (current-buffer))
              #f
              (set-buffer saved-buffer))
          (goto-char saved-point))
        #f)
    (if (and buffer (member buffer (buffer-list)))
        (kill-buffer-object buffer)
        #f)
    (vector-set! session 1 #f)
    #t))

(define completion-list-carrier
  (make-completion-carrier completion-list-open
                           completion-list-render
                           completion-list-update
                           completion-list-close))

(define completion-popup-carrier
  (make-completion-carrier completion-popup-open
                           completion-popup-render
                           completion-popup-update
                           completion-popup-close))

(provide
  completion-accept-text completion-accept-value completion-carrier
  completion-carrier-close completion-carrier-open completion-carrier-render
  completion-carrier-update completion-common-prefix completion-dedupe-by-label
  completion-filter completion-handle-key completion-item completion-item-detail
  completion-item-display completion-item-kind completion-item-label
  completion-item-value completion-items-from-strings completion-list-buffer-name
  completion-list-carrier completion-list-scroll-offset completion-popup-carrier
  completion-prefix-filter
  completion-provider-items completion-result completion-result-message
  completion-result-state completion-result-status completion-state-completing?
  completion-state-cycle completion-state-draft completion-state-history-index
  completion-state-history-newer completion-state-history-older
  completion-state-input completion-state-items completion-state-prompt
  completion-state-provider completion-state-replace-input completion-state-select
  completion-state-selected completion-state-selected-item
  completion-static-provider completion-substring-filter make-completion-carrier
  make-completion-state minibuffer-clear-history! minibuffer-history
  minibuffer-record-history! set-completion-carrier!)
