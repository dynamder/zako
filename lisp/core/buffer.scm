;;; buffer.scm --- wrappers around the native buffer primitives.

(require "util.scm")
(require "vars.scm")
(require "messages.scm")

(define (current-buffer) (%current-buffer))
(define (set-buffer buffer) (%focus-buffer buffer) buffer)
(define (buffer-name buffer) (%buffer-name buffer))
(define (buffer-file-name buffer)
  (let ((path (%buffer-file-name buffer)))
    (if (string=? path "") #f path)))
(define (set-buffer-file-name! buffer path)
  (%set-buffer-file-name! buffer (if path path "")))
(define (buffer-list) (vector->list (%buffer-list)))
(define (buffer-names) (map buffer-name (buffer-list)))
(define (buffer-point buffer) (%buffer-point buffer))
(define (find-buffer name)
  (let ((id (%buffer-find name)))
    (if (= id 0) #f id)))
(define (get-buffer-create name) (%buffer-create name))
(define (kill-buffer-object buffer)
  (clear-buffer-locals! buffer)
  (%buffer-kill buffer))
(define (buffer-text buffer) (%buffer-text buffer))
(define (buffer-size buffer) (%buffer-length buffer))
(define (point) (%buffer-point (%current-buffer)))
(define (goto-char position) (%set-buffer-point! (%current-buffer) position))
(define (point-min) 0)
(define (point-max) (buffer-size (current-buffer)))
(define (buffer-substring start end) (%buffer-substring (%current-buffer) start end))
(define (buffer-char-at position)
  (if (or (< position 0) (>= position (point-max)))
      ""
      (buffer-substring position (+ position 1))))
(define (buffer-line line) (%buffer-line-text (%current-buffer) line))
(define (line-bounds line)
  (let ((v (%buffer-line-bounds (%current-buffer) line)))
    (list (vector-ref v 0) (vector-ref v 1))))
(define (char-line position) (%buffer-char-line (%current-buffer) position))
(define (line-number-at-pos position) (+ 1 (char-line position)))
(define (insert text)
  (let* ((buffer (%current-buffer))
         (position (%buffer-point buffer))
         (region (%point-region buffer)))
    (with-handler
      (lambda (error)
        (error-message (value->string error))
        position)
      (let ((next (%insert-region! buffer position text region)))
        (%set-point-region! buffer next region)
        next))))
(define (insert-char character) (insert (value->string character)))
(define (delete-region start end) (%buffer-delete! (%current-buffer) start end))
(define (buffer-modified? buffer) (%buffer-modified? buffer))
(define (set-buffer-modified! buffer value) (%set-buffer-modified! buffer value))
(define (buffer-read-only? buffer) (%buffer-read-only? buffer))
(define (set-buffer-read-only! buffer value)
  (%set-buffer-read-only! buffer value)
  value)
(define (set-buffer-text! buffer text) (%buffer-set-text! buffer text))
(define (mark)
  (let ((position (%buffer-mark (%current-buffer))))
    (if (< position 0) #f position)))
(define (region)
  (let ((v (%buffer-region (%current-buffer))))
    (if (= (vector-length v) 0)
        #f
        (list (vector-ref v 0) (vector-ref v 1)))))

;; Character classes used by word movement are done natively; these helpers
;; are for commands that need the current line.
(define (current-line-number) (line-number-at-pos (point)))
(define (current-line-index) (char-line (point)))
(define (beginning-of-line-position)
  (car (line-bounds (current-line-index))))
(define (end-of-line-position)
  (car (cdr (line-bounds (current-line-index)))))

(provide
  beginning-of-line-position buffer-char-at buffer-file-name buffer-list
  buffer-modified? buffer-name buffer-names buffer-read-only? buffer-size
  buffer-substring buffer-text
  char-line current-buffer current-line-index delete-region find-buffer
  get-buffer-create goto-char insert kill-buffer-object line-bounds
  line-number-at-pos mark point point-max region set-buffer set-buffer-file-name!
  set-buffer-modified! set-buffer-read-only! set-buffer-text!)
