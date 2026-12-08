;;; window.scm --- window commands and queries.

(require "util.scm")

(define (selected-window) (%selected-window))
(define (window-list) (vector->list (%window-list)))
(define (window-buffer window) (%window-buffer window))
(define (window-width window) (%window-width window))
(define (window-body-height window) (%window-body-height window))
(define (window-rect window)
  (let ((v (%window-rect window)))
    (list (vector-ref v 0) (vector-ref v 1) (vector-ref v 2) (vector-ref v 3))))
(define (split-window-below) (%split-window (selected-window) #f))
(define (split-window-right) (%split-window (selected-window) #t))
(define (delete-window) (%delete-window (selected-window)))
(define (other-window) (%other-window))
(define (recenter) (%window-recenter! (selected-window)))
(define (window-scroll-by delta) (%window-scroll-by! (selected-window) delta))

(provide
  delete-window other-window recenter selected-window split-window-below
  split-window-right window-body-height window-list)
