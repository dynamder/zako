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


;; Mode-line content is UI policy, so it lives here. Rust only clips and
;; colours the string that Scheme writes into the window.
(define (window-modeline-region buffer)
  (if (> (%virtual-count buffer) 0)
      (let ((region (%point-region buffer)))
        (if region
            (string-append "  [V" (number->string region) "]")
            "  [R]"))
      ""))

(define (window-modeline-selection buffer)
  (let ((bounds (%buffer-region buffer)))
    (if (= (vector-length bounds) 0)
        ""
        (string-append
          "  R:"
          (number->string (- (vector-ref bounds 1) (vector-ref bounds 0)))))))

(define (window-modeline-text window)
  (let* ((buffer (window-buffer window))
         (point (%buffer-point buffer))
         (line (+ 1 (%buffer-char-line buffer point)))
         (col (+ 1 (%buffer-char-col buffer point)))
         (modified (if (%buffer-modified? buffer) "*" "-")))
    (string-append
      " " (%buffer-name buffer)
      "  " (%buffer-mode-name buffer)
      "  L" (number->string line) ":" (number->string col)
      "  " modified
      (window-modeline-selection buffer)
      (window-modeline-region buffer))))

(define (refresh-modelines)
  (for-each
    (lambda (window)
      (%set-window-modeline! window (window-modeline-text window)))
    (window-list)))

(provide
  delete-window other-window recenter refresh-modelines selected-window
  split-window-below split-window-right window-body-height window-buffer
  window-list window-width)
