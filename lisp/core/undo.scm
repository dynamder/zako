;;; undo.scm --- explicit boundaries plus undo/redo commands.

(require "messages.scm")
(require "buffer.scm")

(define (undo-boundary)
  (%undo-boundary! (%current-buffer)))

(define (undo)
  (let ((buffer (current-buffer)))
    (if (%buffer-undo! buffer)
        (message "Undo")
        (message "No further undo"))))

(define (redo)
  (let ((buffer (current-buffer)))
    (if (%buffer-redo! buffer)
        (message "Redo")
        (message "No further redo"))))

(provide
  redo undo undo-boundary)
