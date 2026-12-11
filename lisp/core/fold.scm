;;; fold.scm --- source-preserving folds built from virtual Replace spans.
;;;
;;; Folding replaces a source line range with a stand-in and keeps the hidden
;;; text in the span. Unfolding removes the span, so save/LSP still see the
;;; original source the whole time.

(require "util.scm")
(require "vars.scm")
(require "buffer.scm")
(require "messages.scm")
(require "languages.scm")
(require "virtuals.scm")

(define (fold-spans)
  (buffer-local-value '*fold-spans* '()))

(define (set-fold-spans! spans)
  (set-buffer-local! '*fold-spans* spans))

(define (source-line-at text position)
  (let loop ((index 0) (line 0))
    (if (or (>= index position) (>= index (string-length text)))
        line
        (loop (+ index 1)
              (if (char=? (string-ref text index) #\newline)
                  (+ line 1)
                  line)))))

(define (fold-span-at buffer spans position)
  (let loop ((rest spans))
    (if (null? rest)
        #f
        (let ((range (virtual-range buffer (car rest))))
          (if (and (< 0 (vector-length range))
                   (<= (vector-ref range 0) position)
                   (<= position (vector-ref range 1)))
              (car rest)
              (loop (cdr rest)))))))

;; Pick the innermost fold range that contains the source line.
(define (fold-candidate folds line)
  (let loop ((rest folds) (best #f))
    (if (null? rest)
        best
        (let* ((row (car rest))
               (start (vector-ref row 0))
               (end (vector-ref row 1)))
          (loop (cdr rest)
                (if (and (<= start line)
                         (<= line end)
                         (or (not best)
                             (> start (vector-ref best 0))
                             (and (= start (vector-ref best 0))
                                  (< end (vector-ref best 1)))))
                    row
                    best))))))

(define (fold-close-at-point buffer)
  (let ((source-position (source-pos buffer (point))))
    (if (not (number? source-position))
        (message "No fold here")
        (let* ((source (source-text buffer))
               (line (source-line-at source source-position))
               (candidate (fold-candidate (folds) line)))
          (if (not candidate)
              (message "No fold here")
              (let* ((start-line (vector-ref candidate 0))
                     (end-line (vector-ref candidate 1))
                     (start-range (source-line-range buffer start-line))
                     (end-range (source-line-range buffer end-line)))
                (if (or (= (vector-length start-range) 0)
                        (= (vector-length end-range) 0))
                    (message "Fold range is outside the source")
                    (let ((id (virtual-replace buffer
                                               (vector-ref start-range 0)
                                               (vector-ref end-range 1)
                                               "…"
                                               "fold"
                                               #f
                                               #t)))
                      (set-fold-spans! (cons id (fold-spans)))
                      (message "Folded")))))))))

(define (fold-toggle)
  (let* ((buffer (current-buffer))
         (existing (fold-span-at buffer (fold-spans) (point))))
    (if existing
        (begin
          (virtual-remove buffer existing)
          (set-fold-spans!
           (filter (lambda (id) (not (= id existing))) (fold-spans)))
          (message "Unfolded"))
        (fold-close-at-point buffer))))

(define (fold-open-all)
  (let ((buffer (current-buffer)))
    (for-each (lambda (id)
                (with-handler (lambda (error) #f) (virtual-remove buffer id)))
              (fold-spans))
    (set-fold-spans! '())
    (message "Unfolded all")))

(register-command! 'fold-toggle "Fold or unfold the block at point." fold-toggle)
(register-command! 'fold-open-all "Unfold every fold in the buffer." fold-open-all)

(provide fold-open-all fold-toggle)
