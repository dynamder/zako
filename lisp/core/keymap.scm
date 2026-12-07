;;; keymap.scm --- one global keymap as an alist of "chord chord" -> command.

(define *global-keymap* '())
(define global-map 'global-map)
(define *key-prefix* '())

(define (kbd spec)
  (vector->list (%kbd spec)))

(define (key-sequence-string chords)
  (string-join chords " "))

(define (define-key map chords command)
  (let ((key (key-sequence-string chords)))
    (set! *global-keymap* (alist-set key command *global-keymap*))
    command))

(define (lookup-key-exact key)
  (alist-get key *global-keymap* #f))

(define (key-prefix? key)
  (let ((prefix (string-append key " ")))
    (any (lambda (entry) (string-prefix? prefix (car entry))) *global-keymap*)))

(define (current-key-prefix)
  *key-prefix*)
