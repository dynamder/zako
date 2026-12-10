;;; kill-ring.scm --- the kill ring shared by every buffer.
;;;
;;; The ring is a list of strings with the most recent kill at the front.
;;; Commands append to the head with `kill-append` only when the previous
;;; command was the same kill command; `kill-new` starts a fresh entry.
;;;
;;; `kill-ring-version` increments on every change so a stale yank session can
;;; be rejected instead of replacing unrelated text.

(require "util.scm")

(define *kill-ring* '())
(define *kill-ring-max* (box 60))
(define *kill-ring-version* (box 0))

(define (kill-ring) *kill-ring*)

(define (kill-ring-max) (unbox *kill-ring-max*))

(define (set-kill-ring-max! count)
  (set-box! *kill-ring-max* (if (< count 1) 1 count))
  (kill-ring-max))

(define (kill-ring-version) (unbox *kill-ring-version*))

(define (note-kill-ring-change!)
  (set-box! *kill-ring-version* (+ 1 (kill-ring-version))))

(define (kill-ring-ref index)
  (let ((ring (kill-ring)))
    (if (or (null? ring) (< index 0) (>= index (length ring)))
        #f
        (list-ref ring index))))

(define (kill-new text)
  (cond
    ((string=? text "") #f)
    ((and (not (null? (kill-ring)))
          (string=? text (car (kill-ring))))
     #f)
    (else
     (set! *kill-ring* (list-take (cons text (kill-ring)) (kill-ring-max)))
     (note-kill-ring-change!)
     text)))

(define (kill-append text before?)
  (cond
    ((string=? text "") #f)
    ((null? (kill-ring)) (kill-new text))
    (else
     (let* ((previous (car (kill-ring)))
            (combined (if before?
                          (string-append text previous)
                          (string-append previous text))))
       (set! *kill-ring* (cons combined (cdr (kill-ring))))
       (note-kill-ring-change!)
       combined))))

;; yank-pop extends the undo group opened by yank so one undo removes the whole
;; yank cycle, as users expect from Emacs.
(define (yank-pop-command? command)
  (eq? command 'yank-pop))

(provide
  kill-append kill-new kill-ring kill-ring-max kill-ring-ref kill-ring-version
  set-kill-ring-max! yank-pop-command?)
