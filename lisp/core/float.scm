;;; float.scm --- generic floating windows (explicit rect and z order).

(define (float-window-open! buffer x y width height z)
  (%float-window-open! buffer x y width height z))

(define (float-window-move! window x y width height)
  (%float-window-move! window x y width height))

(define (float-window-close! window)
  (%float-window-close! window))

(define (float-window-z window)
  (%float-window-z window))

(define (float-window-rect window)
  (let ((rect (%window-rect window)))
    (list (vector-ref rect 0)
          (vector-ref rect 1)
          (vector-ref rect 2)
          (vector-ref rect 3))))

(define (float-window? window)
  (if (float-window-z window) #t #f))

(provide
  float-window-close! float-window-move! float-window-open! float-window-rect
  float-window-z float-window?)
