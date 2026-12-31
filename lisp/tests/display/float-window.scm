;;; Generic floating windows: explicit rect/z, not selectable, clamped on resize.

(test-start "float-window")
(define private-buffer (current-buffer))
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "background text\nsecond line\n")
(goto-char 0)
(define content-buffer (current-buffer))
(%session-focus-buffer! content-buffer)
(define tiled (selected-window))
(define (rect-of window)
  (let ((rect (%window-rect window)))
    (list (vector-ref rect 0)
          (vector-ref rect 1)
          (vector-ref rect 2)
          (vector-ref rect 3))))

(define private-error
  (with-handler (lambda (error) (value->string error))
                (%float-window-open! private-buffer 0 0 5 2 1)))
(check "private buffer refused" #t (string-contains? private-error "shared buffer"))

(define float-buffer (get-buffer-create "float-test"))
(%buffer-set-text! float-buffer "first\nsecond\nthird\n")
(define window (float-window-open! float-buffer 5 2 20 3 7))
(check "float rect" (list 5 2 20 3) (float-window-rect window))
(check "float z" 7 (float-window-z window))
(check "float predicate" #t (float-window? window))
(check "float absent from window-list" '()
       (filter (lambda (item) (= item window)) (window-list)))
(check "tiled rect untouched" (list 0 0 80 23) (rect-of tiled))

(define select-error
  (with-handler (lambda (error) (value->string error))
                (%select-window! window)))
(check "float selection refused" #t
       (string-contains? select-error "floating windows cannot be selected"))
(check "selected window unchanged" tiled (selected-window))

(define move-tiled-error
  (with-handler (lambda (error) (value->string error))
                (float-window-move! tiled 0 0 5 2)))
(check "moving tiled window refused" #t
       (string-contains? move-tiled-error "window is not floating"))

(define top-buffer (get-buffer-create "float-top"))
(%buffer-set-text! top-buffer "top\n")
(define top-window (float-window-open! top-buffer 5 2 10 1 9))
(%redisplay)
(define snapshot (%frame-snapshot))
(check "snapshot lists lower float" #t
       (string-contains? snapshot "float 1 6:3 20x3 z 7 \"float-test\""))
(check "snapshot lists upper float" #t
       (string-contains? snapshot "float 2 6:3 10x1 z 9 \"float-top\""))
(check "upper z paints over lower" #t
       (and (string-contains? (%frame-row 3) "top")
            (not (string-contains? (%frame-row 3) "first"))))
(check "lower float shows below" #t
       (string-contains? (%frame-row 4) "second"))

(float-window-move! window 1 1 10 2)
(check "moved rect" (list 1 1 10 2) (float-window-rect window))
(check "z unchanged by move" 7 (float-window-z window))
(%redisplay)
(check "moved layer visible" #t (string-contains? (%frame-row 2) "first"))
(define out-of-bounds-error
  (with-handler (lambda (error) (value->string error))
                (float-window-move! window 70 0 20 2)))
(check "out of bounds move refused" #t
       (string-contains? out-of-bounds-error "does not fit"))
(check "failed move keeps rect" (list 1 1 10 2) (float-window-rect window))

(float-window-close! top-window)
(check "closed float is gone" #t
       (with-handler (lambda (error) #t)
                     (begin (float-window-rect top-window) #f)))
(check "tiled rect unchanged after close" (list 0 0 80 23) (rect-of tiled))
(check "window-list unchanged after close" 1 (length (window-list)))
(check "snapshot drops closed float" #f
       (string-contains? (%frame-snapshot) "float-top"))
(float-window-close! window)
(check "all floats closed" #f (string-contains? (%frame-snapshot) "float "))

(define resize-buffer (get-buffer-create "float-resize"))
(%buffer-set-text! resize-buffer "resize\n")
(define resized (float-window-open! resize-buffer 60 10 18 10 3))
(define last-error
  (with-handler (lambda (error) (value->string error))
                (%delete-window tiled)))
(check "deleting last tiled window refused" #t
       (string-contains? last-error "cannot delete the last window"))
(%resize-frame! 40 12)
(check "float clamped on resize" (list 22 1 18 10) (float-window-rect resized))
(check "tiled relayout intact" (list 0 0 40 11) (rect-of tiled))
(%resize-frame! 80 24)
(check "float preserved when it fits again" (list 22 1 18 10)
       (float-window-rect resized))
(check "tiled restored size" (list 0 0 80 23) (rect-of tiled))
(float-window-close! resized)

(kill-buffer-object float-buffer)
(kill-buffer-object top-buffer)
(kill-buffer-object resize-buffer)
