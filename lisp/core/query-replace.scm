;;; query-replace.scm --- interactive literal / regexp replacement.
;;;
;;; The Scheme side owns prompts, keys, case preservation, replacement
;;; expansion and undo boundaries; Rust only finds matches and captures.

(require "util.scm")
(require "vars.scm")
(require "buffer.scm")
(require "window.scm")
(require "messages.scm")
(require "events.scm")
(require "minibuffer.scm")
(require "undo.scm")
(require "isearch.scm")
(require "virtuals.scm")

(define query-replace-help
  "y/SPC replace, n/DEL skip, ! all, . replace+exit, q/RET exit, C-l recenter")

(define (query-replace-unsupported-key? key)
  (or (string=? key ",")
      (string=? key "^")
      (string=? key "u")
      (string=? key "U")
      (string=? key "e")
      (string=? key "E")
      (string=? key "C-r")
      (string=? key "C-w")
      (string=? key "d")))

(define (query-replace-match-start match) (vector-ref match 0))
(define (query-replace-match-end match) (vector-ref match 1))
(define (query-replace-no-match? match) (= (vector-length match) 0))
(define (query-replace-match-empty? match)
  (= (query-replace-match-start match) (query-replace-match-end match)))

(define (query-replace-letter? character)
  (let ((text (string character)))
    (or (not (string=? text (string-upcase text)))
        (not (string=? text (string-downcase text))))))

(define (query-replace-uppercase-letter? character)
  (let ((text (string character)))
    (and (not (string=? text (string-downcase text)))
         (string=? text (string-upcase text)))))

(define (query-replace-capitalize-character character)
  (let ((upper (string-upcase (string character))))
    (if (= (string-length upper) 1)
        (string-ref upper 0)
        character)))

;; Emacs `upcase-initials': upcase each word's first letter, leave the rest.
(define (query-replace-upcase-initials text)
  (let loop ((characters (string->list text))
             (word-start? #t)
             (result '()))
    (if (null? characters)
        (list->string (reverse result))
        (let* ((character (car characters))
               (letter? (query-replace-letter? character))
               (next (if (and letter? word-start?)
                         (query-replace-capitalize-character character)
                         character)))
          (loop (cdr characters)
                (not letter?)
                (cons next result))))))

(define (query-replace-capitalized? text)
  (let loop ((characters (string->list text))
             (word-start? #t)
             (has-letter? #f))
    (if (null? characters)
        has-letter?
        (let* ((character (car characters))
               (letter? (query-replace-letter? character)))
          (if (and letter?
                   word-start?
                   (not (query-replace-uppercase-letter? character)))
              #f
              (loop (cdr characters)
                    (not letter?)
                    (or has-letter? letter?)))))))

(define (query-replace-case-action from matched)
  (if (isearch-case-sensitive? from)
      #f
      (let ((has-upper? (not (string=? matched (string-downcase matched))))
            (has-lower? (not (string=? matched (string-upcase matched)))))
        (cond
          ((not (or has-upper? has-lower?)) #f)
          ((and has-upper? (not has-lower?)) 'upcase)
          ((query-replace-capitalized? matched) 'capitalize)
          (else #f)))))

(define (query-replace-adjust-case action text)
  (cond
    ((eq? action 'upcase) (string-upcase text))
    ((eq? action 'capitalize) (query-replace-upcase-initials text))
    (else text)))

(define (query-replace-group-text groups matched index)
  (cond
    ((= index 0) matched)
    ((< index (vector-length groups)) (vector-ref groups index))
    (else
     (error (string-append "Invalid replacement: no capture group "
                           (number->string index))))))

;; Emacs `replace-match' replacement syntax: \&, \1..\9, \\, \?.
(define (query-replace-expand-regexp to groups matched)
  (let loop ((index 0) (result ""))
    (if (>= index (string-length to))
        result
        (let ((character (string-ref to index)))
          (if (char=? character #\\)
              (if (>= (+ index 1) (string-length to))
                  (error "Invalid use of \\ in replacement text")
                  (let ((next (string-ref to (+ index 1))))
                    (cond
                      ((char=? next #\&)
                       (loop (+ index 2)
                             (string-append
                              result
                              (query-replace-group-text groups matched 0))))
                      ((char=? next #\\)
                       (loop (+ index 2) (string-append result "\\")))
                      ((char=? next #\?)
                       (loop (+ index 2) (string-append result "?")))
                      ((and (>= (char->integer next) 49)
                            (<= (char->integer next) 57))
                       (let ((group (- (char->integer next) 48)))
                         (loop (+ index 2)
                               (string-append
                                result
                                (query-replace-group-text groups matched group)))))
                      (else
                       (error "Invalid use of \\ in replacement text")))))
              (loop (+ index 1)
                    (string-append result (substring to index (+ index 1)))))))))

(define (query-replace-find mode from case-sensitive? start)
  (if (> start (buffer-size (current-buffer)))
      (vector)
      (if (eq? mode 'regexp)
          (%buffer-search-regexp-forward (current-buffer) start from case-sensitive?)
          (%buffer-search-forward (current-buffer) start from case-sensitive?))))

(define (query-replace-next-start match)
  (if (query-replace-match-empty? match)
      (+ (query-replace-match-start match) 1)
      (query-replace-match-end match)))

(define (query-replace-replace-match!
         mode from to match case-sensitive? region)
  (let* ((buffer (current-buffer))
         (start (query-replace-match-start match))
         (end (query-replace-match-end match))
         (at-eof (= start (buffer-size buffer)))
         (zero-width (= start end))
         (matched (buffer-substring start end))
         (replacement
          (if (eq? mode 'regexp)
              (query-replace-expand-regexp
               to
               (%buffer-regexp-groups
                (current-buffer) start end from case-sensitive?)
               matched)
              (query-replace-adjust-case
               (query-replace-case-action from matched) to))))
    (delete-region-in buffer start end region)
    (insert-region buffer start replacement region)
    (cond
      ((not zero-width) (+ start (string-length replacement)))
      ;; Advance past the original zero-width position exactly once; at EOF
      ;; return one past the buffer so the next search stops instead of
      ;; matching the same empty position forever.
      (at-eof (+ (buffer-size buffer) 1))
      (else (+ start 1 (string-length replacement))))))

(define (query-replace-all-literal from to case-sensitive? start region)
  (let* ((buffer (current-buffer))
         (size (buffer-size buffer))
         (matches (%buffer-search-all buffer start size from case-sensitive?
                                      (+ (- size start) 1)))
         (count (vector-length matches)))
    (let loop ((index (- count 1)) (after-last #f))
      (if (< index 0)
          (begin
            (if after-last
                (set-point-region! buffer after-last region)
                #f)
            count)
          (let* ((match (vector-ref matches index))
                 (match-start (query-replace-match-start match))
                 (match-end (query-replace-match-end match))
                 (matched (buffer-substring match-start match-end))
                 (replacement (query-replace-adjust-case
                               (query-replace-case-action from matched) to))
                 (delta (- (string-length replacement) (- match-end match-start))))
            (delete-region-in buffer match-start match-end region)
            (insert-region buffer match-start replacement region)
            (loop (- index 1)
                  (if after-last
                      (+ after-last delta)
                      (+ match-start (string-length replacement)))))))))

(define (query-replace-all-from mode from to case-sensitive? start region)
  ;; Literal search returns every match from one buffer snapshot, so applying
  ;; them backwards avoids both the per-match full-text clone and the position
  ;; bookkeeping of a forward loop.
  (if (eq? mode 'literal)
      (query-replace-all-literal from to case-sensitive? start region)
      (let loop ((start start) (count 0))
        (let ((match (query-replace-find mode from case-sensitive? start)))
          (if (query-replace-no-match? match)
              count
              (loop (query-replace-replace-match!
                     mode from to match case-sensitive? region)
                    (+ count 1)))))))

(define (query-replace-all mode from to)
  (let ((buffer (current-buffer)))
    (query-replace-all-from mode from to (isearch-case-sensitive? from)
                            (point) (point-region buffer))))

(define (query-replace-hide-overlay! buffer overlay)
  (if overlay
      (begin (%overlay-remove buffer overlay) #f)
      #f))

(define (query-replace-show! buffer overlay match)
  (let ((overlay (query-replace-hide-overlay! buffer overlay)))
    (if (query-replace-match-empty? match)
        #f
        (%overlay-add buffer
                      (query-replace-match-start match)
                      (query-replace-match-end match)
                      "isearch"))))

(define (query-replace-prompt mode from to)
  (string-append "Query replacing "
                 (if (eq? mode 'regexp) "regexp " "")
                 from " with " to ": (y/n/!/. /q/?)"))

(define (query-replace-read-action buffer prompt)
  (let loop ((note #f))
    (if note (%set-echo! note #f) (%set-echo! prompt #f))
    (let ((event (next-event)))
      (cond
        ((not (= (current-buffer) buffer)) 'buffer-changed)
        ((string=? (vector-ref event 0) "key")
         (if (key-triggers-command? event)
             (let ((key (vector-ref event 1)))
               (cond
                 ((string=? key "?") (loop query-replace-help))
                 ((string=? key "C-l") (recenter) (loop #f))
                 ((string=? key "y") 'act)
                 ((string=? key "Y") 'act)
                 ((string=? key " ") 'act)
                 ((string=? key "n") 'skip)
                 ((string=? key "N") 'skip)
                 ((string=? key "Backspace") 'skip)
                 ((string=? key "DEL") 'skip)
                 ((string=? key "!") 'automatic)
                 ((string=? key ".") 'act-exit)
                 ((string=? key "q") 'exit)
                 ((string=? key "Enter") 'exit)
                 ((string=? key "C-g") 'cancel)
                 ((query-replace-unsupported-key? key)
                  (loop "Key not supported"))
                 (else 'unknown)))
             (loop note)))
        ((string=? (vector-ref event 0) "resize")
         (%resize-frame! (vector-ref event 1) (vector-ref event 2))
         (loop note))
        ((string=? (vector-ref event 0) "quit") 'cancel)
        ((string=? (vector-ref event 0) "paste")
         (loop "Use y/n/!/. /q/?"))
        (else (loop note))))))

(define (query-replace-finish count)
  (message (string-append "Replaced " (number->string count)
                          " occurrence" (if (= count 1) "" "s"))))

(define (query-replace-hide-and-replace!
         buffer overlay-box mode from to match case-sensitive? region)
  (set-box! overlay-box
            (query-replace-hide-overlay! buffer (unbox overlay-box)))
  (query-replace-replace-match! mode from to match case-sensitive? region))

(define (query-replace-loop
         buffer mode from to case-sensitive? start region overlay-box)
  (let loop ((start start) (count 0))
    (let ((match (query-replace-find mode from case-sensitive? start)))
      (if (query-replace-no-match? match)
          (begin (query-replace-finish count) count)
          (let ((overlay (query-replace-show! buffer (unbox overlay-box) match)))
            (set-box! overlay-box overlay)
            (set-point-region! buffer (query-replace-match-end match) region)
            (refresh-modelines)
            (undo-boundary)
            (let ((action (query-replace-read-action
                           buffer (query-replace-prompt mode from to))))
              (cond
                ((eq? action 'act)
                 (loop (query-replace-hide-and-replace!
                        buffer overlay-box mode from to match case-sensitive?
                        region)
                       (+ count 1)))
                ((eq? action 'skip)
                 (loop (query-replace-next-start match) count))
                ((eq? action 'automatic)
                 (let* ((next (query-replace-hide-and-replace!
                               buffer overlay-box mode from to match case-sensitive?
                               region))
                        (more (query-replace-all-from
                               mode from to case-sensitive? next region))
                        (total (+ count 1 more)))
                   (query-replace-finish total)
                   total))
                ((eq? action 'act-exit)
                 (query-replace-hide-and-replace!
                  buffer overlay-box mode from to match case-sensitive? region)
                 (query-replace-finish (+ count 1))
                 (+ count 1))
                ((eq? action 'exit)
                 (query-replace-hide-overlay! buffer overlay)
                 (query-replace-finish count)
                 count)
                ((eq? action 'cancel)
                 (query-replace-hide-overlay! buffer overlay)
                 (error "Quit"))
                ((eq? action 'buffer-changed)
                 (query-replace-hide-overlay! buffer overlay)
                 (error "Query replace aborted: buffer changed"))
                (else
                 (query-replace-hide-overlay! buffer overlay)
                 (query-replace-finish count)
                 count))))))))

(define (query-replace-safe-cleanup! buffer overlay)
  (with-handler
    (lambda (error) #f)
    (begin
      (query-replace-hide-overlay! buffer overlay)
      (%set-echo! "" #f))))

(define (query-replace-error-result? result)
  (and (vector? result)
       (= (vector-length result) 2)
       (eq? (vector-ref result 0) 'error)))

(define (query-replace-run mode from to)
  (let* ((buffer (current-buffer))
         (case-sensitive? (isearch-case-sensitive? from))
         (overlay (box #f))
         (start (point))
         (region (point-region buffer))
         (outcome
          (with-handler
            (lambda (error)
              (query-replace-safe-cleanup! buffer (unbox overlay))
              (vector 'error (value->string error)))
            (query-replace-loop
             buffer mode from to case-sensitive? start region overlay))))
    (if (query-replace-error-result? outcome)
        (error (vector-ref outcome 1))
        outcome)))

(define (query-replace-command)
  (let ((from (read-from-minibuffer "Query replace: " "")))
    (if (string=? from "")
        (message "Cancelled")
        (let ((to (read-from-minibuffer
                   (string-append "Query replace " from " with: ") "")))
          (query-replace-run 'literal from to)))))

(define (query-replace-regexp-command)
  (let ((from (read-from-minibuffer "Query replace regexp: " "")))
    (if (string=? from "")
        (message "Cancelled")
        (let ((to (read-from-minibuffer
                   (string-append "Query replace regexp " from " with: ") "")))
          (query-replace-run 'regexp from to)))))

(register-command! 'query-replace
                   "Replace occurrences of a literal string."
                   query-replace-command)
(register-command! 'query-replace-regexp
                   "Replace occurrences matching a regexp."
                   query-replace-regexp-command)

(provide
  query-replace-all query-replace-adjust-case query-replace-case-action
  query-replace-expand-regexp query-replace-upcase-initials)
