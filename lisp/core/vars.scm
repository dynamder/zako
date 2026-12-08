;;; vars.scm --- buffer-local variables, command registry, define-command.

(require "util.scm")

(define *buffer-local-defaults* '())
(define *buffer-locals* '())
(define *commands* '())

(define (register-buffer-local-default! name value)
  (set! *buffer-local-defaults*
        (alist-set name value *buffer-local-defaults*)))

(define (buffer-local-table buffer)
  (let ((entry (assoc buffer *buffer-locals*)))
    (if entry
        (cdr entry)
        '())))

(define (buffer-local-value name default)
  (let* ((buffer (%current-buffer))
         (table (buffer-local-table buffer))
         (entry (assq name table)))
    (if entry (cdr entry) default)))

(define (set-buffer-local! name value)
  (let* ((buffer (%current-buffer))
         (table (buffer-local-table buffer))
         (new-table (cons (cons name value) (alist-remove name table))))
    (set! *buffer-locals*
          (cons (cons buffer new-table)
                (alist-remove buffer *buffer-locals*)))
    value))

(define (buffer-local-bound? name)
  (let* ((buffer (%current-buffer))
         (table (buffer-local-table buffer)))
    (if (assq name table) #t #f)))

(define (clear-buffer-locals! buffer)
  (set! *buffer-locals* (alist-remove buffer *buffer-locals*)))

(define (register-command! symbol doc . rest)
  ;; Store the function value rather than resolving the symbol later: a module
  ;; mangles its own bindings, so evaluating the symbol from here would not find
  ;; a command defined inside a module. Two-argument registrations still fall
  ;; back to symbol resolution in `command-lookup`.
  (let ((function (if (null? rest) #f (car rest))))
    (set! *commands* (cons (list symbol doc function)
                           (alist-remove symbol *commands*)))
    symbol))

(define (command-lookup symbol)
  (let ((entry (assq symbol *commands*)))
    (cond
      ((not entry) #f)
      ((car (cdr (cdr entry))) (car (cdr (cdr entry))))
      (else (with-handler (lambda (error) #f) (eval symbol))))))

(define (command-doc symbol)
  (let ((entry (assq symbol *commands*)))
    (if entry (car (cdr entry)) #f)))

(define (command-symbols)
  (map car *commands*))

(define (command-names)
  (map (lambda (symbol) (symbol->string symbol)) (command-symbols)))

(define-syntax define-buffer-local
  (syntax-rules ()
    [(_ name default)
     (begin
       (register-buffer-local-default! 'name default)
       (define (name) (buffer-local-value 'name default)))]))

(define-syntax setq-local
  (syntax-rules ()
    [(_ name value) (set-buffer-local! 'name value)]))

(define-syntax with-buffer-locals
  (syntax-rules ()
    [(_ (name ...) body ...)
     (let ((name (name)) ...) body ...)]))

(define-syntax define-command
  (syntax-rules ()
    [(_ name doc body ...)
     (begin
       (define (name) body ...)
       (register-command! 'name doc name))]))

(provide
  register-buffer-local-default! buffer-local-table buffer-local-value
  set-buffer-local! buffer-local-bound? clear-buffer-locals!
  register-command! command-lookup command-doc command-symbols command-names
  define-buffer-local setq-local with-buffer-locals define-command)
