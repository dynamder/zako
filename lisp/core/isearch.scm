;;; isearch.scm --- incremental literal / regexp search in the current buffer.
;;;
;;; The Scheme side owns direction, wrapping, prompts, smart-case and regexp
;;; errors; Rust only answers "where is the next/previous match".

(require "util.scm")
(require "vars.scm")
(require "buffer.scm")
(require "window.scm")
(require "events.scm")
(require "virtuals.scm")

;; #(mode direction query origin match failing wrapped error status)
(define (isearch-state mode direction query origin match failing wrapped error status)
  (vector mode direction query origin match failing wrapped error status))

(define (isearch-state-mode state) (vector-ref state 0))
(define (isearch-state-direction state) (vector-ref state 1))
(define (isearch-state-query state) (vector-ref state 2))
(define (isearch-state-origin state) (vector-ref state 3))
(define (isearch-state-match state) (vector-ref state 4))
(define (isearch-state-failing state) (vector-ref state 5))
(define (isearch-state-wrapped state) (vector-ref state 6))
(define (isearch-state-error state) (vector-ref state 7))
(define (isearch-state-status state) (vector-ref state 8))

(define (isearch-state-with-status state status)
  (isearch-state (isearch-state-mode state)
                 (isearch-state-direction state)
                 (isearch-state-query state)
                 (isearch-state-origin state)
                 (isearch-state-match state)
                 (isearch-state-failing state)
                 (isearch-state-wrapped state)
                 (isearch-state-error state)
                 status))

(define *isearch-literal-string* (box ""))
(define *isearch-regexp-string* (box ""))
(define *isearch-highlight-limit* 1000)

;; The region the search started in. Moving point during the loop must not
;; silently fall back to Real.
(define *isearch-region* (box #f))

(define (isearch-goto! buffer position)
  (set-point-region! buffer position (unbox *isearch-region*)))

(define (isearch-last-string mode)
  (unbox (if (eq? mode 'regexp) *isearch-regexp-string* *isearch-literal-string*)))

(define (isearch-set-last-string! mode text)
  (set-box! (if (eq? mode 'regexp) *isearch-regexp-string* *isearch-literal-string*) text))

(define (isearch-case-sensitive? query)
  (not (string=? query (string-downcase query))))

(define (isearch-search mode buffer direction start query case-sensitive)
  (cond
    ((eq? mode 'regexp)
     (if (eq? direction 'forward)
         (%buffer-search-regexp-forward buffer start query case-sensitive)
         (%buffer-search-regexp-backward buffer start query case-sensitive)))
    ((eq? direction 'forward)
     (%buffer-search-forward buffer start query case-sensitive))
    (else
     (%buffer-search-backward buffer start query case-sensitive))))

;; A regexp being typed is often invalid; keep that condition in the state
;; instead of letting it unwind the search loop.
(define (isearch-attempt mode buffer direction start query case-sensitive)
  (if (eq? mode 'regexp)
      (with-handler
        (lambda (error) (list 'invalid (value->string error)))
        (list 'ok (isearch-search mode buffer direction start query case-sensitive)))
      (list 'ok (isearch-search mode buffer direction start query case-sensitive))))

(define (isearch-no-match? result)
  (= (vector-length result) 0))

(define (isearch-match-start match) (vector-ref match 0))
(define (isearch-match-end match) (vector-ref match 1))

(define (isearch-match-empty? match)
  (= (isearch-match-start match) (isearch-match-end match)))

;; A zero-width match repeated without advancing would keep the search stuck.
(define (isearch-same-empty-match? previous match)
  (and previous
       match
       (isearch-match-empty? previous)
       (isearch-match-empty? match)
       (= (isearch-match-start previous) (isearch-match-start match))))

;; A concurrent edit can leave the cached match beyond the end of the buffer.
(define (isearch-match-in-bounds? buffer match)
  (and match
       (>= (isearch-match-start match) 0)
       (<= (isearch-match-start match) (isearch-match-end match))
       (<= (isearch-match-end match) (buffer-size buffer))))

(define (isearch-range-in-bounds? buffer start end)
  (and (>= start 0)
       (<= start end)
       (<= end (buffer-size buffer))))

(define (isearch-forward-start advance? previous-match origin)
  (cond
    ((not previous-match) origin)
    ((not advance?) (isearch-match-start previous-match))
    ((isearch-match-empty? previous-match)
     (+ (isearch-match-start previous-match) 1))
    (else (isearch-match-end previous-match))))

(define (isearch-backward-start advance? previous-match origin)
  (cond
    ((not previous-match) origin)
    ((not advance?) (isearch-match-end previous-match))
    (else (isearch-match-start previous-match))))

;; Returns (ok MATCH WRAPPED) or (invalid MESSAGE).
(define (isearch-run-query mode direction query origin advance? previous-match failing?)
  (if (string=? query "")
      (list 'ok #f #f)
      (let* ((buffer (current-buffer))
             (case-sensitive (isearch-case-sensitive? query))
             (start (cond
                      (failing? origin)
                      ((eq? direction 'forward)
                       (isearch-forward-start advance? previous-match origin))
                      (else
                       (isearch-backward-start advance? previous-match origin))))
             (direct (isearch-attempt mode buffer direction start query case-sensitive)))
        (cond
          ((eq? (car direct) 'invalid) direct)
          ((not (isearch-no-match? (car (cdr direct))))
           (let ((match (car (cdr direct))))
             (if (and advance? (isearch-same-empty-match? previous-match match))
                 (list 'ok #f #f)
                 (list 'ok match #f))))
          (else
           (let* ((wrap-start (if (eq? direction 'forward)
                                  0
                                  (buffer-size buffer)))
                  (wrapped (isearch-attempt
                            mode buffer direction wrap-start query case-sensitive)))
             (cond
               ((eq? (car wrapped) 'invalid) wrapped)
               ((isearch-no-match? (car (cdr wrapped))) (list 'ok #f #f))
               ((and advance?
                     (isearch-same-empty-match? previous-match (car (cdr wrapped))))
                (list 'ok #f #f))
               (else (list 'ok (car (cdr wrapped)) #t)))))))))

(define (isearch-result-state mode direction query origin result previous-match)
  (if (eq? (car result) 'invalid)
      (isearch-state mode direction query origin previous-match
                     #t #f (car (cdr result)) 'active)
      (let ((match (car (cdr result)))
            (wrapped (car (cdr (cdr result)))))
        (if match
            (isearch-state mode direction query origin match #f wrapped #f 'active)
            (isearch-state mode direction query origin previous-match
                           #t wrapped #f 'active)))))

(define (isearch-initial-state mode direction origin)
  (let ((query (isearch-last-string mode)))
    (if (string=? query "")
        (isearch-state mode direction query origin #f #f #f #f 'active)
        (isearch-result-state
         mode direction query origin
         (isearch-run-query mode direction query origin #f #f #f)
         #f))))

(define (isearch-edit state query)
  (let ((mode (isearch-state-mode state))
        (direction (isearch-state-direction state))
        (origin (isearch-state-origin state)))
    (if (string=? query "")
        (isearch-state mode direction query origin #f #f #f #f 'active)
        (isearch-result-state
         mode direction query origin
         (isearch-run-query mode direction query origin #f
                            (isearch-state-match state)
                            (isearch-state-failing state))
         (isearch-state-match state)))))

(define (isearch-insert-text state text)
  (isearch-edit state (string-append (isearch-state-query state) text)))

(define (isearch-repeat state direction)
  (let ((mode (isearch-state-mode state))
        (query (isearch-state-query state))
        (origin (isearch-state-origin state)))
    (if (string=? query "")
        (isearch-state mode direction query origin #f #f #f #f 'active)
        (isearch-result-state
         mode direction query origin
         (isearch-run-query mode direction query origin #t
                            (isearch-state-match state)
                            (isearch-state-failing state))
         (isearch-state-match state)))))

(define (isearch-transition state key)
  (cond
    ((string=? key "C-g") (isearch-state-with-status state 'cancelled))
    ((string=? key "Esc") (isearch-state-with-status state 'cancelled))
    ((string=? key "Enter") (isearch-state-with-status state 'accepted))
    ((string=? key "C-s") (isearch-repeat state 'forward))
    ((string=? key "C-r") (isearch-repeat state 'backward))
    ((string=? key "Backspace")
     (isearch-edit state (%string-drop-last (isearch-state-query state))))
    (else
     (let ((character (%key-char key)))
       (if (string=? character "")
           state
           (isearch-edit state (string-append (isearch-state-query state) character)))))))

(define (isearch-prompt state)
  (if (isearch-state-error state)
      (isearch-state-error state)
      (string-append
       (if (isearch-state-failing state) "Failing " "")
       (if (eq? (isearch-state-mode state) 'regexp) "Regexp " "")
       "I-search"
       (if (eq? (isearch-state-direction state) 'backward) " backward: " ": ")
       (isearch-state-query state)
       (if (isearch-state-wrapped state) " [Wrapped]" ""))))

(define (isearch-hide-overlays! buffer overlays)
  (for-each (lambda (overlay) (%overlay-remove buffer overlay)) overlays)
  '())

;; Every highlight goes through this guard: an overlay whose range raced past
;; the buffer end is skipped instead of raising out of the isearch handler.
(define (isearch-add-overlay! buffer created start end face)
  (if (isearch-range-in-bounds? buffer start end)
      (let ((overlay (%overlay-add buffer start end face)))
        (set-box! created (cons overlay (unbox created)))
        overlay)
      #f))

(define (isearch-visible-range buffer)
  (let ((window (selected-window)))
    (if (= (window-buffer window) buffer)
        (let* ((range (%window-visible-range window))
               (size (buffer-size buffer))
               (start (min (max (vector-ref range 0) 0) size))
               (end (min (max (vector-ref range 1) start) size)))
          (vector start end))
        (vector 0 0))))

(define (isearch-search-all mode buffer start end query case-sensitive)
  (if (eq? mode 'regexp)
      (%buffer-search-regexp-all
       buffer start end query case-sensitive *isearch-highlight-limit*)
      (%buffer-search-all
       buffer start end query case-sensitive *isearch-highlight-limit*)))

(define (isearch-lazy-overlays buffer created matches)
  (let loop ((rest (vector->list matches)) (overlays '()))
    (if (null? rest)
        (reverse overlays)
        (let ((match (car rest)))
          (loop (cdr rest)
                (if (isearch-match-empty? match)
                    overlays
                    (let ((overlay (isearch-add-overlay!
                                    buffer created
                                    (isearch-match-start match)
                                    (isearch-match-end match)
                                    "isearch-lazy")))
                      (if overlay (cons overlay overlays) overlays))))))))

(define (isearch-show-highlights! buffer state)
  (let ((created (box '())))
    (with-handler
      (lambda (error)
        (isearch-hide-overlays! buffer (unbox created))
        '())
      (let ((match (isearch-state-match state))
            (query (isearch-state-query state)))
        (cond
          ((or (isearch-state-error state) (isearch-state-failing state))
           (if (and (isearch-match-in-bounds? buffer match)
                    (not (isearch-match-empty? match)))
               (let ((overlay (isearch-add-overlay!
                               buffer created
                               (isearch-match-start match)
                               (isearch-match-end match)
                               "isearch-fail")))
                 (if overlay (list overlay) '()))
               '()))
          ;; A stale cached match drops its highlights rather than raising.
          ((or (not match)
               (string=? query "")
               (not (isearch-match-in-bounds? buffer match)))
           '())
          (else
           (let* ((range (isearch-visible-range buffer))
                  (matches (isearch-search-all
                            (isearch-state-mode state)
                            buffer
                            (vector-ref range 0)
                            (vector-ref range 1)
                            query
                            (isearch-case-sensitive? query)))
                  (overlays (isearch-lazy-overlays buffer created matches)))
             (if (isearch-match-empty? match)
                 overlays
                 (let ((overlay (isearch-add-overlay!
                                 buffer created
                                 (isearch-match-start match)
                                 (isearch-match-end match)
                                 "isearch")))
                   (if overlay
                       (append overlays (list overlay))
                       overlays))))))))))

;; Applies one state to the editor and returns the current overlay ids.
(define (isearch-apply! buffer overlays state note)
  (let ((overlays (isearch-hide-overlays! buffer overlays)))
    (cond
      ((eq? (isearch-state-status state) 'accepted)
       (if (and (not (string=? (isearch-state-query state) ""))
                (not (isearch-state-error state)))
           (isearch-set-last-string! (isearch-state-mode state)
                                     (isearch-state-query state))
           #f)
       (%set-echo! "" #f)
       '())
      ((eq? (isearch-state-status state) 'cancelled)
       (isearch-goto! buffer (isearch-state-origin state))
       (%set-echo! "" #f)
       '())
      (else
       (let ((match (isearch-state-match state)))
         (cond
           ((or (not match)
                (not (isearch-match-in-bounds? buffer match)))
            (if (string=? (isearch-state-query state) "")
                (isearch-goto! buffer (isearch-state-origin state))
                #f))
           ((isearch-state-failing state) #f)
           ((eq? (isearch-state-direction state) 'forward)
            (isearch-goto! buffer (isearch-match-start match)))
           (else (isearch-goto! buffer (isearch-match-end match))))
         (let ((overlays (isearch-show-highlights! buffer state)))
           (%set-echo! (if note note (isearch-prompt state)) #f)
           (refresh-modelines)
           overlays))))))

(define (isearch-restore-origin buffer origin)
  (if (= (current-buffer) buffer)
      (with-handler (lambda (error) #f) (isearch-goto! buffer origin))
      #f))

(define (isearch-cancel! buffer overlays origin)
  (isearch-hide-overlays! buffer overlays)
  (isearch-restore-origin buffer origin)
  (%set-echo! "" #f))

(define (isearch-safe-cleanup! buffer overlays origin)
  (with-handler
    (lambda (error) #f)
    (begin
      (isearch-hide-overlays! buffer overlays)
      (isearch-restore-origin buffer origin)
      (%set-echo! "" #f))))

(define (isearch-loop buffer origin overlays-box state)
  (let ((initial-overlays (isearch-apply! buffer '() state #f)))
    (set-box! overlays-box initial-overlays)
    (let loop ((state state) (overlays initial-overlays))
      (if (not (eq? (isearch-state-status state) 'active))
          (isearch-state-status state)
          (let ((event (next-event)))
            (cond
              ((not (= (current-buffer) buffer))
               (isearch-safe-cleanup! buffer overlays origin)
               'aborted)
              ((string=? (vector-ref event 0) "key")
               (if (key-triggers-command? event)
                   (let* ((key (vector-ref event 1))
                          (next (isearch-transition state key))
                          (ignored? (eq? next state))
                          (next (if ignored? state next))
                          (overlays (isearch-apply!
                                     buffer overlays next
                                     (if ignored? "Key ignored" #f))))
                     (set-box! overlays-box overlays)
                     (loop next overlays))
                   (loop state overlays)))
              ((string=? (vector-ref event 0) "paste")
               (let* ((next (isearch-insert-text state (vector-ref event 1)))
                      (overlays (isearch-apply! buffer overlays next #f)))
                 (set-box! overlays-box overlays)
                 (loop next overlays)))
              ((string=? (vector-ref event 0) "resize")
               (%resize-frame! (vector-ref event 1) (vector-ref event 2))
               (let ((overlays (isearch-apply! buffer overlays state #f)))
                 (set-box! overlays-box overlays)
                 (loop state overlays)))
              ((string=? (vector-ref event 0) "quit")
               (isearch-cancel! buffer overlays origin)
               'cancelled)
              (else (loop state overlays))))))))

(define (isearch-error-result? result)
  (and (vector? result)
       (= (vector-length result) 2)
       (eq? (vector-ref result 0) 'error)))

(define (isearch-run mode direction)
  (let* ((buffer (current-buffer))
         (origin (point))
         (region (point-region buffer))
         (overlays (box '()))
         (state (isearch-initial-state mode direction origin))
         (outcome
          (with-handler
            (lambda (error)
              (isearch-safe-cleanup! buffer (unbox overlays) origin)
              (vector 'error (value->string error)))
            (begin
              (set-box! *isearch-region* region)
              (isearch-loop buffer origin overlays state)))))
    (cond
      ((isearch-error-result? outcome) (error (vector-ref outcome 1)))
      ((eq? outcome 'cancelled) (error "Quit"))
      ((eq? outcome 'aborted) (error "Search aborted: buffer changed"))
      (else outcome))))

(define (isearch-forward)
  (isearch-run 'literal 'forward))

(define (isearch-backward)
  (isearch-run 'literal 'backward))

(define (isearch-forward-regexp)
  (isearch-run 'regexp 'forward))

(define (isearch-backward-regexp)
  (isearch-run 'regexp 'backward))

;; Non-interactive helpers. They move point but do not wrap, build overlays or
;; read keys; the incremental loop owns those policies. Point lands after a
;; forward match and before a backward match, so repeated calls advance.
(define (isearch-business mode direction query)
  (let* ((buffer (current-buffer))
         (region (point-region buffer))
         (case-sensitive (isearch-case-sensitive? query))
         (found (isearch-search mode buffer direction (point) query case-sensitive)))
    (if (isearch-no-match? found)
        #f
        (begin
          (set-box! *isearch-region* region)
          (isearch-goto! buffer (if (eq? direction 'forward)
                                    (isearch-match-end found)
                                    (isearch-match-start found)))
          found))))

(define (search-forward query)
  (isearch-business 'literal 'forward query))

(define (search-backward query)
  (isearch-business 'literal 'backward query))

(define (search-forward-regexp query)
  (isearch-business 'regexp 'forward query))

(define (search-backward-regexp query)
  (isearch-business 'regexp 'backward query))

(register-command! 'isearch-forward "Search forward incrementally." isearch-forward)
(register-command! 'isearch-backward "Search backward incrementally." isearch-backward)
(register-command! 'isearch-forward-regexp
                   "Search forward incrementally with a regexp."
                   isearch-forward-regexp)
(register-command! 'isearch-backward-regexp
                   "Search backward incrementally with a regexp."
                   isearch-backward-regexp)

(provide
  isearch-backward isearch-backward-regexp isearch-case-sensitive?
  isearch-forward isearch-forward-regexp isearch-initial-state
  isearch-state-direction isearch-state-error isearch-state-failing
  isearch-state-match isearch-state-mode isearch-state-origin
  isearch-state-query isearch-state-status isearch-state-wrapped
  isearch-transition search-backward search-backward-regexp
  search-forward search-forward-regexp)
