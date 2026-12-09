;;; isearch.scm --- incremental literal search in the current buffer.
;;;
;;; The Scheme side owns direction, wrapping, prompts and smart-case; Rust
;;; only answers "where is the next/previous literal match".

(require "util.scm")
(require "vars.scm")
(require "buffer.scm")
(require "window.scm")

;; #(direction query origin match failing wrapped status)
(define (isearch-state direction query origin match failing wrapped status)
  (vector direction query origin match failing wrapped status))

(define (isearch-state-direction state) (vector-ref state 0))
(define (isearch-state-query state) (vector-ref state 1))
(define (isearch-state-origin state) (vector-ref state 2))
(define (isearch-state-match state) (vector-ref state 3))
(define (isearch-state-failing state) (vector-ref state 4))
(define (isearch-state-wrapped state) (vector-ref state 5))
(define (isearch-state-status state) (vector-ref state 6))

(define (isearch-state-with-status state status)
  (isearch-state (isearch-state-direction state)
                 (isearch-state-query state)
                 (isearch-state-origin state)
                 (isearch-state-match state)
                 (isearch-state-failing state)
                 (isearch-state-wrapped state)
                 status))

(define *isearch-string* (box ""))
(define (isearch-last-string) (unbox *isearch-string*))
(define (isearch-set-last-string! text) (set-box! *isearch-string* text))

(define (isearch-case-sensitive? query)
  (not (string=? query (string-downcase query))))

(define (isearch-search buffer direction start query case-sensitive)
  (if (eq? direction 'forward)
      (%buffer-search-forward buffer start query case-sensitive)
      (%buffer-search-backward buffer start query case-sensitive)))

(define (isearch-no-match? result)
  (= (vector-length result) 0))

(define (isearch-match-start match) (vector-ref match 0))
(define (isearch-match-end match) (vector-ref match 1))

;; Returns #(match wrapped), with match = #f when neither the first attempt
;; nor the wrap found anything.
(define (isearch-run-query direction query origin advance? previous-match failing?)
  (if (string=? query "")
      (vector #f #f)
      (let* ((buffer (current-buffer))
             (case-sensitive (isearch-case-sensitive? query))
             (start (cond
                      (failing? origin)
                      (previous-match
                       (if (eq? direction 'forward)
                           (if advance?
                               (isearch-match-end previous-match)
                               (isearch-match-start previous-match))
                           (if advance?
                               (isearch-match-start previous-match)
                               (isearch-match-end previous-match))))
                      (else origin)))
             (found (isearch-search buffer direction start query case-sensitive)))
        (if (isearch-no-match? found)
            (let* ((wrap-start (if (eq? direction 'forward)
                                   0
                                   (buffer-size buffer)))
                   (wrapped (isearch-search buffer direction wrap-start query case-sensitive)))
              (if (isearch-no-match? wrapped)
                  (vector #f #f)
                  (vector wrapped #t)))
            (vector found #f)))))

(define (isearch-result-state direction query origin result previous-match)
  (let ((match (vector-ref result 0)))
    (if match
        (isearch-state direction query origin match #f (vector-ref result 1) 'active)
        (isearch-state direction query origin previous-match #t
                       (vector-ref result 1) 'active))))

(define (isearch-initial-state direction origin)
  (let ((query (isearch-last-string)))
    (if (string=? query "")
        (isearch-state direction query origin #f #f #f 'active)
        (isearch-result-state
         direction query origin
         (isearch-run-query direction query origin #f #f #f)
         #f))))

(define (isearch-edit state query)
  (let ((direction (isearch-state-direction state))
        (origin (isearch-state-origin state)))
    (if (string=? query "")
        (isearch-state direction query origin #f #f #f 'active)
        (isearch-result-state
         direction query origin
         (isearch-run-query direction query origin #f
                            (isearch-state-match state)
                            (isearch-state-failing state))
         (isearch-state-match state)))))

(define (isearch-insert-text state text)
  (isearch-edit state (string-append (isearch-state-query state) text)))

(define (isearch-repeat state direction)
  (let ((query (isearch-state-query state))
        (origin (isearch-state-origin state)))
    (if (string=? query "")
        (isearch-state direction query origin #f #f #f 'active)
        (isearch-result-state
         direction query origin
         (isearch-run-query direction query origin #t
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
  (let ((base (cond
                ((and (isearch-state-failing state)
                      (eq? (isearch-state-direction state) 'backward))
                 "Failing I-search backward: ")
                ((isearch-state-failing state) "Failing I-search: ")
                ((eq? (isearch-state-direction state) 'backward) "I-search backward: ")
                (else "I-search: "))))
    (string-append base
                   (isearch-state-query state)
                   (if (isearch-state-wrapped state) " [Wrapped]" ""))))

(define (isearch-hide-overlay! buffer overlay)
  (if overlay
      (begin (%overlay-remove buffer overlay) #f)
      #f))

(define (isearch-show-match! buffer overlay match face)
  (let ((overlay (isearch-hide-overlay! buffer overlay)))
    (%overlay-add buffer (isearch-match-start match) (isearch-match-end match) face)))

;; Applies one state to the editor and returns the current overlay id.
(define (isearch-apply! buffer overlay state note)
  (cond
    ((eq? (isearch-state-status state) 'accepted)
     (if (not (string=? (isearch-state-query state) ""))
         (isearch-set-last-string! (isearch-state-query state))
         #f)
     (isearch-hide-overlay! buffer overlay)
     (%set-echo! "" #f)
     #f)
    ((eq? (isearch-state-status state) 'cancelled)
     (isearch-hide-overlay! buffer overlay)
     (goto-char (isearch-state-origin state))
     (%set-echo! "" #f)
     #f)
    (else
     (let* ((match (isearch-state-match state))
            (overlay (if match
                         (isearch-show-match!
                          buffer overlay match
                          (if (isearch-state-failing state) "isearch-fail" "isearch"))
                         (isearch-hide-overlay! buffer overlay))))
       (cond
         ((not match)
          (if (string=? (isearch-state-query state) "")
              (goto-char (isearch-state-origin state))
              #f))
         ((isearch-state-failing state) #f)
         ((eq? (isearch-state-direction state) 'forward)
          (goto-char (isearch-match-start match)))
         (else (goto-char (isearch-match-end match))))
       (%set-echo! (if note note (isearch-prompt state)) #f)
       (refresh-modelines)
       overlay))))

(define (isearch-restore-origin buffer origin)
  (if (= (current-buffer) buffer)
      (with-handler (lambda (error) #f) (goto-char origin))
      #f))

(define (isearch-cancel! buffer overlay origin)
  (isearch-hide-overlay! buffer overlay)
  (isearch-restore-origin buffer origin)
  (%set-echo! "" #f))

(define (isearch-safe-cleanup! buffer overlay origin)
  (with-handler
    (lambda (error) #f)
    (begin
      (isearch-hide-overlay! buffer overlay)
      (isearch-restore-origin buffer origin)
      (%set-echo! "" #f))))

(define (isearch-loop buffer origin overlay-box state)
  (let ((initial-overlay (isearch-apply! buffer #f state #f)))
    (set-box! overlay-box initial-overlay)
    (let loop ((state state) (overlay initial-overlay))
      (if (not (eq? (isearch-state-status state) 'active))
          (isearch-state-status state)
          (let ((event (next-event)))
            (cond
              ((not (= (current-buffer) buffer))
               (isearch-safe-cleanup! buffer overlay origin)
               'aborted)
              ((string=? (vector-ref event 0) "key")
               (let* ((key (vector-ref event 1))
                      (next (isearch-transition state key))
                      (ignored? (eq? next state))
                      (next (if ignored? state next))
                      (overlay (isearch-apply!
                                buffer overlay next
                                (if ignored? "Key ignored" #f))))
                 (set-box! overlay-box overlay)
                 (loop next overlay)))
              ((string=? (vector-ref event 0) "paste")
               (let* ((next (isearch-insert-text state (vector-ref event 1)))
                      (overlay (isearch-apply! buffer overlay next #f)))
                 (set-box! overlay-box overlay)
                 (loop next overlay)))
              ((string=? (vector-ref event 0) "resize")
               (%resize-frame! (vector-ref event 1) (vector-ref event 2))
               (loop state overlay))
              ((string=? (vector-ref event 0) "quit")
               (isearch-cancel! buffer overlay origin)
               'cancelled)
              (else (loop state overlay))))))))

(define (isearch-run direction)
  (let* ((buffer (current-buffer))
         (origin (point))
         (overlay (box #f))
         (state (isearch-initial-state direction origin))
         (outcome
          (with-handler
            (lambda (error)
              (isearch-safe-cleanup! buffer (unbox overlay) origin)
              (error (value->string error)))
            (isearch-loop buffer origin overlay state))))
    (cond
      ((eq? outcome 'cancelled) (error "Quit"))
      ((eq? outcome 'aborted) (error "Search aborted: buffer changed"))
      (else outcome))))

(define (isearch-forward)
  (isearch-run 'forward))

(define (isearch-backward)
  (isearch-run 'backward))

;; Non-interactive helpers. They move point but do not wrap, build overlays or
;; read keys; the incremental loop owns those policies. Point lands after a
;; forward match and before a backward match, so repeated calls advance.
(define (search-forward query)
  (let ((found (%buffer-search-forward (current-buffer)
                                       (point)
                                       query
                                       (isearch-case-sensitive? query))))
    (if (isearch-no-match? found)
        #f
        (begin
          (goto-char (isearch-match-end found))
          found))))

(define (search-backward query)
  (let ((found (%buffer-search-backward (current-buffer)
                                        (point)
                                        query
                                        (isearch-case-sensitive? query))))
    (if (isearch-no-match? found)
        #f
        (begin
          (goto-char (isearch-match-start found))
          found))))

(register-command! 'isearch-forward "Search forward incrementally." isearch-forward)
(register-command! 'isearch-backward "Search backward incrementally." isearch-backward)

(provide
  isearch-backward isearch-case-sensitive? isearch-forward
  isearch-initial-state isearch-state-direction isearch-state-failing
  isearch-state-match isearch-state-origin isearch-state-query
  isearch-state-status isearch-state-wrapped isearch-transition
  search-backward search-forward)
