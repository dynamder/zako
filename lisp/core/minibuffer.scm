;;; minibuffer.scm --- a small Scheme event loop for prompts.

(require "util.scm")
(require "messages.scm")
(require "events.scm")

(define (set-minibuffer! active prompt input)
  (%set-minibuffer! active prompt input))

(define (minibuffer-finish)
  (%set-minibuffer! #f "" ""))

(define (minibuffer-completion-candidates text table)
  (filter (lambda (candidate) (string-prefix? text candidate)) table))

(define (minibuffer-complete text table)
  (if (null? table)
      text
      (let ((candidates (minibuffer-completion-candidates text table)))
        (cond
          ((null? candidates) (message "No match") text)
          ((null? (cdr candidates)) (car candidates))
          (else
            (let ((prefix (common-prefix candidates)))
              (if (string=? prefix text)
                  (begin (message "Incomplete") text)
                  prefix)))))))

(define (minibuffer-loop prompt initial table)
  (set-minibuffer! #t prompt initial)
  (let loop ((text initial))
    (let* ((event (next-event))
           (kind (vector-ref event 0)))
      (cond
        ((string=? kind "key")
         (if (key-triggers-command? event)
             (let ((key (vector-ref event 1)))
               (cond
                 ((string=? key "C-g")
                  (minibuffer-finish)
                  (error "Quit"))
                 ((string=? key "Enter")
                  (minibuffer-finish)
                  text)
                 ((string=? key "Tab")
                  (let ((completed (minibuffer-complete text table)))
                    (set-minibuffer! #t prompt completed)
                    (loop completed)))
                 ((string=? key "Backspace")
                  (let ((next (%string-drop-last text)))
                    (set-minibuffer! #t prompt next)
                    (loop next)))
                 (else
                   (let ((character (%key-char key)))
                     (if (string=? character "")
                         (loop text)
                         (let ((next (string-append text character)))
                           (set-minibuffer! #t prompt next)
                           (loop next)))))))
             (loop text)))
        ((string=? kind "paste")
         (let ((next (string-append text (vector-ref event 1))))
           (set-minibuffer! #t prompt next)
           (loop next)))
        ((string=? kind "resize")
         (%resize-frame! (vector-ref event 1) (vector-ref event 2))
         (loop text))
        ((string=? kind "quit")
         (minibuffer-finish)
         (error "Quit"))
        (else (loop text))))))

(define (read-from-minibuffer prompt initial)
  (minibuffer-loop prompt initial '()))

(define (completing-read prompt initial table)
  (minibuffer-loop prompt initial table))

(provide
  completing-read minibuffer-complete minibuffer-finish read-from-minibuffer)
