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
     (completion-result 'show state "No match"))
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
        (completion-result 'show state "No match"))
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
(define completion-count-face "completion-count")
(%define-face completion-count-face "light-yellow" "" #f #f #f #f)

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
(define completion-candidate-limit-default 17)

(define *completion-candidate-limit* (box completion-candidate-limit-default))
(define (completion-candidate-limit) (unbox *completion-candidate-limit*))
(define (set-completion-candidate-limit! limit)
  (if (and (number? limit) (= limit (floor limit)) (> limit 0))
      (begin
        (set-box! *completion-candidate-limit* limit)
        limit)
      (error (string-append "completion candidate limit must be a positive integer: "
                            (value->string limit)))))

(define *completion-popup-position* (box 'below-prompt))
(define (completion-popup-position) (unbox *completion-popup-position*))
(define (completion-popup-position-valid? position)
  (or (procedure? position)
      (eq? position 'below-prompt)
      (eq? position 'above-minibuffer)
      (eq? position 'at-point)))
(define (set-completion-popup-position! position)
  (if (completion-popup-position-valid? position)
      (begin (set-box! *completion-popup-position* position) position)
      (error (string-append "unknown completion popup position: "
                            (value->string position)))))

(define (completion-popup-clamp value low high)
  (if (<= high low)
      #f
      (min (max value low) high)))

(define (completion-pad-right text width)
  (if (>= (string-length text) width)
      text
      (string-append text (replicate " " (- width (string-length text))))))

(define (completion-count-prefix state)
  (let* ((items (completion-state-items state))
         (total (length items))
         (selected (completion-state-selected state))
         (label
          (if (and (>= selected 0) (< selected total))
              (string-append (number->string (+ selected 1)) "/" (number->string total))
              (string-append (if (completion-state-completing? state) "*" "!")
                             "/" (number->string total)))))
    (string-append (completion-pad-right label 6) " ")))

(define *completion-prompt-geometry* (box #f))

(define (prompt-line-point prompt input)
  (+ 1
     (%display-width prompt)
     (%display-width input)))

(define (prompt-line-wrap-width prompt input)
  (let ((frame-width (vector-ref (%frame-size) 0)))
    (if (and (> frame-width 0)
             (>= (* 5 (prompt-line-point prompt input)) (* 4 frame-width)))
        frame-width
        0)))

(define (completion-wrap-text text width)
  (if (<= width 0)
      (list text)
      (let loop ((index 0) (used 0) (chunk "") (chunks '()))
        (if (>= index (string-length text))
            (reverse (cons chunk chunks))
            (let* ((character (substring text index (+ index 1)))
                   (advance (%display-width character)))
              (if (and (> used 0) (> (+ used advance) width))
                  (loop index 0 "" (cons chunk chunks))
                  (loop (+ index 1) (+ used advance)
                        (string-append chunk character) chunks)))))))

(define (completion-wrapped-offset chunks index)
  (let loop ((rest chunks) (consumed 0) (breaks 0))
    (if (or (null? rest) (null? (cdr rest)))
        (+ index breaks)
        (let ((boundary (+ consumed (string-length (car rest)))))
          (if (<= boundary index)
              (loop (cdr rest) boundary (+ breaks 1))
              (+ index breaks))))))

(define (prompt-line-layout prefix prompt input wrap?)
  (let* ((line (string-append prefix prompt input))
         (width (if wrap? (prompt-line-wrap-width prompt input) 0))
         (chunks (completion-wrap-text line width))
         (text (string-join chunks "\n"))
         (prefix-end (completion-wrapped-offset chunks (string-length prefix)))
         (prompt-end (completion-wrapped-offset
                      chunks
                      (+ (string-length prefix) (string-length prompt)))))
    (vector text (length chunks) prefix-end prompt-end (string-length text))))

(define (prompt-line-layout-text layout) (vector-ref layout 0))
(define (prompt-line-layout-rows layout) (vector-ref layout 1))
(define (prompt-line-layout-prefix-end layout) (vector-ref layout 2))
(define (prompt-line-layout-prompt-end layout) (vector-ref layout 3))
(define (prompt-line-layout-length layout) (vector-ref layout 4))

(define (completion-prompt-layout state wrap?)
  (prompt-line-layout (completion-count-prefix state)
                      (completion-state-prompt state)
                      (completion-state-input state)
                      wrap?))

(define (prompt-line-overlays! buffer layout)
  (let ((prefix-end (prompt-line-layout-prefix-end layout))
        (prompt-end (prompt-line-layout-prompt-end layout))
        (line-length (prompt-line-layout-length layout)))
    (if (> line-length 0)
        (%overlay-add buffer 0 line-length "minibuffer")
        #f)
    (if (> prefix-end 0)
        (%overlay-add buffer 0 prefix-end completion-count-face)
        #f)
    (%overlay-add buffer prefix-end prompt-end "minibuffer-prompt")
    buffer))

(define (prompt-line-anchor! layout height)
  (let ((rows (prompt-line-layout-rows layout)))
    (if (> rows height)
        (let ((bounds (%buffer-line-bounds (%minibuffer-buffer)
                                           (- rows height))))
          (%set-window-start! (%minibuffer-window) (vector-ref bounds 0)))
        (%set-window-start! (%minibuffer-window) 0))
    layout))

(define (prompt-line-draw! layout text height)
  (let ((buffer (%minibuffer-buffer)))
    (%set-minibuffer-content! text)
    (prompt-line-overlays! buffer layout)
    (%set-buffer-point! buffer (prompt-line-layout-length layout))
    (%set-minibuffer-height! height)
    (prompt-line-anchor! layout height)
    (%set-minibuffer-active! #t)
    buffer))

(define (completion-first-line text)
  (let loop ((index 0))
    (cond
      ((>= index (string-length text)) text)
      ((let ((character (string-ref text index)))
         (or (char=? character #\newline) (char=? character #\return)))
       (substring text 0 index))
      (else (loop (+ index 1))))))

(define (completion-truncate-text text width)
  (cond
    ((<= width 0) "")
    ((<= (%display-width text) width) text)
    (else
     (let loop ((index 0) (used 0) (acc ""))
       (if (>= index (string-length text))
           (string-append acc "…")
           (let* ((character (substring text index (+ index 1)))
                  (advance (%display-width character)))
             (if (> (+ used advance) (- width 1))
                 (string-append acc "…")
                 (loop (+ index 1) (+ used advance)
                       (string-append acc character)))))))))

(define (completion-pad-display text width)
  (let ((current (%display-width text)))
    (if (>= current width)
        text
        (string-append text (replicate " " (- width current))))))

(define (completion-round10 value)
  (* 10 (quotient (+ value 9) 10)))

(define (completion-left-label item)
  (let ((label (completion-item-label item))
        (kind (completion-item-kind item)))
    (if (string=? kind "")
        label
        (string-append label " (" kind ")"))))

(define (completion-candidate-line item left-width right-width)
  (let* ((left (completion-truncate-text (completion-left-label item) left-width))
         (right (completion-truncate-text
                 (completion-first-line (completion-item-detail item))
                 right-width)))
    (if (string=? right "")
        left
        (string-append (completion-pad-display left left-width) "  " right))))

(define (completion-slice items offset count)
  (let loop ((rest items) (index 0) (remaining count) (acc '()))
    (cond
      ((or (null? rest) (<= remaining 0)) (reverse acc))
      ((< index offset) (loop (cdr rest) (+ index 1) remaining acc))
      (else
       (loop (cdr rest) (+ index 1) (- remaining 1) (cons (car rest) acc))))))

(define (completion-max-left-width items)
  (let loop ((rest items) (widest 0))
    (if (null? rest)
        widest
        (loop (cdr rest)
              (max widest (%display-width (completion-left-label (car rest))))))))

(define (completion-candidate-lines items offset selected left-width right-width width)
  (let loop ((rest items) (index offset) (acc '()))
    (if (null? rest)
        (reverse acc)
        (let* ((item (car rest))
               (line (completion-candidate-line item left-width right-width))
               (rendered (if (= index selected)
                             (completion-pad-display line width)
                             line)))
          (loop (cdr rest) (+ index 1) (cons rendered acc))))))

(define (completion-margin-scroll offset selected total count)
  (let* ((count (max 1 count))
         (margin (max (min 2 (quotient count 2)) 0))
         (max-offset (max 0 (- total count)))
         (clamped (min (max offset 0) max-offset)))
    (if (and (>= selected 0) (< selected total))
        (let ((next
               (cond
                 ((< selected (+ clamped margin))
                  (- selected margin))
                 ((>= selected (+ clamped (- count margin)))
                  (+ (- selected count) margin 1))
                 (else clamped))))
          (min (max next 0) max-offset))
        clamped)))

(define (completion-minibuffer-text layout candidate-lines)
  (let ((prompt-text (prompt-line-layout-text layout)))
    (if (null? candidate-lines)
        prompt-text
        (string-append prompt-text "\n" (string-join candidate-lines "\n")))))

(define (completion-render-minibuffer! layout candidate-lines selected-relative height)
  (let* ((text (completion-minibuffer-text layout candidate-lines))
         (prompt-rows (prompt-line-layout-rows layout))
         (buffer (prompt-line-draw! layout text height)))
    (if (and (>= selected-relative 0) (< selected-relative (length candidate-lines)))
        (let ((bounds (%buffer-line-bounds buffer (+ prompt-rows selected-relative))))
          (%overlay-add buffer (vector-ref bounds 0) (vector-ref bounds 1)
                        completion-selection-face))
        #f)
    #t))

(define (completion-prompt-open state)
  (vector 0 0 1))

(define (completion-prompt-draw state session)
  (let* ((items (completion-state-items state))
         (total (length items))
         (selected (completion-state-selected state))
         (limit (completion-candidate-limit))
         (size (%frame-size))
         (frame-width (vector-ref size 0))
         (frame-height (vector-ref size 1))
         (layout (completion-prompt-layout state #t))
         (prompt-rows (prompt-line-layout-rows layout))
         (wanted (if (= total 0)
                     prompt-rows
                     (max (vector-ref session 2) (+ prompt-rows limit))))
         (height (max 1 (min wanted frame-height))))
    (vector-set! session 2 wanted)
    (let* ((capacity (max 0 (- height prompt-rows)))
           (visible (min total capacity))
           (offset (if (<= visible 0)
                       0
                       (completion-margin-scroll (vector-ref session 0)
                                                 selected total visible)))
           (visible-items (completion-slice items offset visible))
           (local-width (max 20
                             (completion-round10
                              (completion-max-left-width visible-items))))
           (desired-left (max (vector-ref session 1) local-width))
           (left-width (min desired-left (max 0 (- frame-width 3))))
           (right-width (min 80
                             (quotient frame-width 2)
                             (max 0 (- frame-width left-width 2))))
           (lines (completion-candidate-lines visible-items offset selected
                                              left-width right-width frame-width))
           (selected-relative (if (and (>= selected offset)
                                       (< selected (+ offset visible)))
                                  (- selected offset)
                                  -1)))
      (vector-set! session 0 offset)
      (vector-set! session 1 desired-left)
      (set-box! *completion-prompt-geometry* (list height prompt-rows))
      (completion-render-minibuffer! layout lines selected-relative height)
      #t)))

(define (completion-prompt-render state session)
  (completion-prompt-draw state session))

(define (completion-prompt-update state session)
  (completion-prompt-draw state session))

(define (completion-prompt-close session)
  (%set-minibuffer-content! "")
  (%set-minibuffer-height! 1)
  (set-box! *completion-prompt-geometry* #f)
  #t)

(define (completion-minibuffer-rect)
  (let ((rect (%window-rect (%minibuffer-window))))
    (list (vector-ref rect 0)
          (vector-ref rect 1)
          (vector-ref rect 2)
          (vector-ref rect 3))))

(define (completion-rect-valid? rect)
  (if (not rect)
      #f
      (let* ((size (%frame-size))
             (frame-width (vector-ref size 0))
             (frame-height (vector-ref size 1))
             (minibuffer (completion-minibuffer-rect))
             (content-height (list-ref minibuffer 1))
             (x (list-ref rect 0))
             (y (list-ref rect 1))
             (width (list-ref rect 2))
             (height (list-ref rect 3)))
        (if (and (> width 0) (> height 0)
                 (>= x 0) (>= y 0)
                 (<= (+ x width) frame-width)
                 (<= (+ y height) content-height)
                 (<= content-height frame-height))
            (list x y width height)
            #f))))

(define (completion-below-prompt-rect state)
  (if (= (length (completion-state-items state)) 0)
      #f
      (let* ((predicted-rows
              (prompt-line-layout-rows (completion-prompt-layout state #t)))
             (geometry (unbox *completion-prompt-geometry*)))
        (if geometry
            (let* ((minibuffer (completion-minibuffer-rect))
                   (x (list-ref minibuffer 0))
                   (y (list-ref minibuffer 1))
                   (width (list-ref minibuffer 2))
                   (height (list-ref minibuffer 3))
                   (prompt-rows (car (cdr geometry)))
                   (rows (max 0 (- height prompt-rows))))
              (if (and (> width 0) (>= rows 1))
                  (list x (+ y prompt-rows) width rows)
                  #f))
            (let* ((size (%frame-size))
                   (frame-width (vector-ref size 0))
                   (frame-height (vector-ref size 1))
                   (limit (completion-candidate-limit))
                   (height (max 1
                                (min (+ predicted-rows limit) frame-height)))
                   (rows (max 0 (- height predicted-rows))))
              (if (and (> frame-width 0) (>= rows 1))
                  (list 0 (+ (- frame-height height) predicted-rows)
                        frame-width rows)
                  #f))))))

(define (completion-at-point-rect state)
  (let* ((size (%frame-size))
         (frame-width (vector-ref size 0))
         (minibuffer (completion-minibuffer-rect))
         (content-height (list-ref minibuffer 1))
         (total (length (completion-state-items state))))
    (if (or (<= frame-width 0) (< content-height 1))
        #f
        (let* ((width (max 1 (min completion-popup-width frame-width)))
               (height (max 1 (min (max 1 total) completion-popup-max-height content-height)))
               (window (selected-window))
               (rect (%window-rect window))
               (window-x (vector-ref rect 0))
               (window-y (vector-ref rect 1))
               (body-height (max 1 (%window-body-height window)))
               (buffer (%window-buffer window))
               (position (%buffer-point buffer))
               (start (%window-start window))
               (raw-row (- (%buffer-char-line buffer position)
                           (%buffer-char-line buffer start)))
               (row (min (max raw-row 0) (max 0 (- body-height 1))))
               (point-row (+ window-y row))
               (point-col (+ window-x (%buffer-display-col buffer position)))
               (below (+ point-row 1))
               (y (if (<= (+ below height) content-height)
                      below
                      (- point-row height)))
               (x (if (= width frame-width)
                      0
                      (completion-popup-clamp point-col 0 (- frame-width width))))
               (clamped-y (if (= height content-height)
                              0
                              (completion-popup-clamp y 0 (- content-height height)))))
          (if (and x clamped-y)
              (completion-rect-valid? (list x clamped-y width height))
              #f)))))

(define (completion-above-minibuffer-rect state)
  (let* ((size (%frame-size))
         (frame-width (vector-ref size 0))
         (minibuffer (completion-minibuffer-rect))
         (content-height (list-ref minibuffer 1))
         (total (length (completion-state-items state))))
    (if (or (<= frame-width 0) (< content-height 1))
        #f
        (let* ((height (max 1 (min (max 1 total)
                                   completion-popup-max-height
                                   content-height)))
               (y (- content-height height)))
          (if (>= y 0)
              (completion-rect-valid? (list 0 y frame-width height))
              #f)))))

(define (completion-custom-rect state position)
  (let ((rect (position state)))
    (if (not rect)
        #f
        (if (and (list? rect) (= (length rect) 4))
            (let* ((width (list-ref rect 2))
                   (height (list-ref rect 3))
                   (size (%frame-size))
                   (frame-width (vector-ref size 0))
                   (minibuffer (completion-minibuffer-rect))
                   (content-height (list-ref minibuffer 1)))
              (if (or (<= width 0) (<= height 0)
                      (> width frame-width) (> height content-height))
                  #f
                  (let ((max-x (- frame-width width))
                        (max-y (- content-height height)))
                    (let ((x (if (= max-x 0)
                                 0
                                 (completion-popup-clamp (list-ref rect 0) 0 max-x)))
                          (y (if (= max-y 0)
                                 0
                                 (completion-popup-clamp (list-ref rect 1) 0 max-y))))
                      (if (and x y)
                          (completion-rect-valid? (list x y width height))
                          #f)))))
            (error "completion popup position function must return a rect or #f")))))

(define (completion-popup-rect state)
  (let ((position (completion-popup-position)))
    (cond
      ((eq? position 'below-prompt) (completion-below-prompt-rect state))
      ((eq? position 'above-minibuffer) (completion-above-minibuffer-rect state))
      ((eq? position 'at-point) (completion-at-point-rect state))
      ((procedure? position) (completion-custom-rect state position))
      (else
       (error (string-append "unknown completion popup position: "
                             (value->string position)))))))

(define (completion-popup-show-prompt-count! state)
  (if (%minibuffer-state)
      (let* ((layout (completion-prompt-layout state #t))
             (rows (prompt-line-layout-rows layout))
             (height (max 1 (min rows (vector-ref (%frame-size) 1)))))
        (completion-render-minibuffer! layout '() -1 height))
      #f))

(define (completion-float-open state)
  (let* ((saved-window (selected-window))
         (saved-buffer (current-buffer))
         (saved-point (point))
         (rect (completion-popup-rect state)))
    (if rect
        (let* ((buffer (get-buffer-create completion-list-buffer-name))
               (window (%float-window-open! buffer
                                             (list-ref rect 0)
                                             (list-ref rect 1)
                                             (list-ref rect 2)
                                             (list-ref rect 3)
                                             completion-popup-z)))
          (vector buffer window saved-window saved-buffer saved-point 0 #f))
        (vector #f #f saved-window saved-buffer saved-point 0 #f))))

(define (completion-float-draw state session)
  (completion-popup-show-prompt-count! state)
  (let ((rect (completion-popup-rect state)))
    (cond
      ((not rect)
       (if (vector-ref session 1)
           (%float-window-close! (vector-ref session 1))
           #f)
       (vector-set! session 1 #f)
       #t)
      (else
       (if (not (vector-ref session 0))
           (vector-set! session 0 (get-buffer-create completion-list-buffer-name))
           #f)
       (if (vector-ref session 1)
           (%float-window-move! (vector-ref session 1)
                                (list-ref rect 0)
                                (list-ref rect 1)
                                (list-ref rect 2)
                                (list-ref rect 3))
           (vector-set! session 1
                        (%float-window-open! (vector-ref session 0)
                                             (list-ref rect 0)
                                             (list-ref rect 1)
                                             (list-ref rect 2)
                                             (list-ref rect 3)
                                             completion-popup-z)))
       (let ((result (completion-list-render-buffer
                      state
                      (vector-ref session 0)
                      (vector-ref session 1)
                      (vector-ref session 5))))
         (vector-set! session 5 (vector-ref result 0))
         (vector-set! session 6 (vector-ref result 1))
         #t)))))

(define (completion-float-close session)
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

(define (completion-popup-open state)
  (if (eq? (completion-popup-position) 'below-prompt)
      (vector 'below-prompt (completion-prompt-open state))
      (vector 'floating (completion-float-open state))))

(define (completion-popup-draw state session)
  (if (eq? (vector-ref session 0) 'below-prompt)
      (completion-prompt-draw state (vector-ref session 1))
      (completion-float-draw state (vector-ref session 1))))

(define (completion-popup-render state session)
  (completion-popup-draw state session))

(define (completion-popup-update state session)
  (completion-popup-draw state session))

(define (completion-popup-close session)
  (if (eq? (vector-ref session 0) 'below-prompt)
      (completion-prompt-close (vector-ref session 1))
      (completion-float-close (vector-ref session 1))))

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
  *completion-candidate-limit* *completion-popup-position*
  completion-accept-text completion-accept-value completion-candidate-limit
  completion-carrier completion-carrier-close completion-carrier-open
  completion-carrier-render completion-carrier-update completion-common-prefix
  completion-count-prefix completion-dedupe-by-label completion-filter
  completion-first-line completion-handle-key completion-item
  completion-item-detail completion-item-display completion-item-kind
  completion-item-label completion-item-value completion-items-from-strings
  completion-list-buffer-name completion-list-carrier
  completion-list-scroll-offset completion-margin-scroll completion-popup-carrier
  completion-popup-clamp completion-popup-position completion-popup-rect
  completion-prefix-filter completion-provider-items completion-result
  completion-result-message completion-result-state completion-result-status
  completion-state-completing? completion-state-cycle completion-state-draft
  completion-state-history-index completion-state-history-newer
  completion-state-history-older completion-state-input completion-state-items
  completion-state-prompt completion-state-provider
  completion-state-replace-input completion-state-select
  completion-state-selected completion-state-selected-item
  completion-static-provider completion-substring-filter
  make-completion-carrier make-completion-state minibuffer-clear-history!
  minibuffer-history minibuffer-record-history! prompt-line-draw!
  prompt-line-layout prompt-line-layout-rows prompt-line-layout-text
  set-completion-carrier!
  set-completion-candidate-limit! set-completion-popup-position!)