;;; keymap.scm --- global and buffer-local keymaps.
;;;
;;; A keymap is a mutable vector `#(keymap ALIST)` so it can be passed around
;;; by value while `define-key` still mutates the same map. Commands are
;;; stored as symbols; `run-command` resolves the symbol at call time.

(require "util.scm")
(require "vars.scm")

(define (make-keymap)
  (vector 'keymap '()))

(define (keymap? map)
  (and (vector? map)
       (= (vector-length map) 2)
       (eq? (vector-ref map 0) 'keymap)))

(define (keymap-entries map)
  (vector-ref map 1))

(define (keymap-clear! map)
  (vector-set! map 1 '()))

(define (keymap-set! map key command)
  (vector-set! map 1 (alist-set key command (vector-ref map 1)))
  command)

(define (keymap-lookup map key)
  (alist-get key (vector-ref map 1) #f))

(define (keymap-prefix? map key)
  (let ((prefix (string-append key " ")))
    (any (lambda (entry) (string-prefix? prefix (car entry)))
         (keymap-entries map))))

(define global-map (make-keymap))

;; Buffer-local overlay map. `#f` means "use the global map only".
(define-buffer-local *local-keymap* #f)

(define *key-prefix* (box '()))
(define (key-prefix) (unbox *key-prefix*))
(define (set-key-prefix! value) (set-box! *key-prefix* value))

(define (kbd spec)
  (vector->list (%kbd spec)))

(define (key-sequence-string chords)
  (string-join chords " "))

(define (use-local-map map)
  (set-buffer-local! '*local-keymap* map)
  map)

(define (local-keymap)
  (*local-keymap*))

(define (clear-local-map)
  (set-buffer-local! '*local-keymap* #f))

(define (define-key map chords command)
  (if (keymap? map)
      (keymap-set! map (key-sequence-string chords) command)
      (error "define-key expects a keymap"))
  command)

(define (lookup-key-exact key)
  (let ((local (local-keymap)))
    (or (and local (keymap-lookup local key))
        (keymap-lookup global-map key))))

(define (key-prefix? key)
  (let ((local (local-keymap)))
    (or (and local (keymap-prefix? local key))
        (keymap-prefix? global-map key))))

(define (current-key-prefix)
  (key-prefix))

(provide
  *local-keymap* define-key global-map kbd key-prefix key-prefix?
  key-sequence-string keymap-clear! keymap-entries lookup-key-exact
  make-keymap set-key-prefix! use-local-map)
