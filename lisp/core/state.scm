;;; state.scm --- the observable state document.
;;;
;;; Shape only; the viewer decides what to do with it. Objects are explicit
;;; `(vector 'object key value key value ...)` so the Rust serializer never has
;;; to guess whether an empty list is an array or an object.

(require "util.scm")
(require "messages.scm")
(require "buffer.scm")
(require "window.scm")

(define (json-object fields)
  (list->vector (cons 'object (apply append fields))))

(define (buffer-state buffer)
  (json-object
    (list
      (list 'id buffer)
      (list 'name (buffer-name buffer))
      (list 'file (%buffer-file-name buffer))
      (list 'modified (%buffer-modified? buffer))
      (list 'point (%buffer-point buffer))
      (list 'line (+ 1 (%buffer-char-line buffer (%buffer-point buffer))))
      (list 'col (+ 1 (%buffer-char-col buffer (%buffer-point buffer))))
      (list 'mode (%buffer-mode-name buffer))
      (list 'size (%buffer-length buffer))
      (list 'diagnostics (%buffer-diagnostics-count buffer)))))

(define (window-state window)
  (json-object
    (list
      (list 'id window)
      (list 'buffer (window-buffer window))
      (list 'selected (= window (selected-window)))
      (list 'rect (%window-rect window))
      (list 'start (%window-start window))
      (list 'modeline (%window-modeline window))
      (list 'width (window-width window))
      (list 'height (window-body-height window)))))

(define (minibuffer-state)
  (let ((state (%minibuffer-state)))
    (if state
        (json-object
          (list (list 'prompt (vector-ref state 0))
                (list 'input (vector-ref state 1))))
        'null)))

(define (task-state entry)
  (json-object
    (list (list 'id (vector-ref entry 0))
          (list 'kind (vector-ref entry 1))
          (list 'status (vector-ref entry 2)))))

(define (zako-state)
  (json-object
    (list
      (list 'cwd (%getcwd))
      (list 'frame (json-object (list (list 'size (%frame-size)))))
      (list 'buffers (map buffer-state (buffer-list)))
      (list 'windows (map window-state (window-list)))
      (list 'tasks (map task-state (vector->list (%task-list))))
      (list 'echo (current-message))
      (list 'minibuffer (minibuffer-state))
      (list 'lsp (json-object (list (list 'status (or (%extension-status "lsp") "off"))))))))

(provide zako-state)
