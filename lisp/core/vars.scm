;;; vars.scm --- buffer-local variables, command registry, define-command.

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

(define (register-command! symbol doc . ignored)
  ;; Keymaps and M-x store symbols, and the function is resolved at call time.
  ;; That makes redefining a command through `eval`/`load` take effect without
  ;; rebuilding the command table. The old function argument is accepted and
  ;; ignored for compatibility with the first prototype.
  (set! *commands* (cons (list symbol doc) (alist-remove symbol *commands*)))
  symbol)

(define (command-lookup symbol)
  (if (assq symbol *commands*)
      (with-handler (lambda (error) #f) (eval symbol))
      #f))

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
