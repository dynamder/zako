;;; diagnostics.scm --- unified diagnostic list, navigation and jumps.

(require "util.scm")
(require "vars.scm")
(require "messages.scm")
(require "keymap.scm")
(require "buffer.scm")
(require "modes.scm")

(define diagnostics-list-buffer-name "*Diagnostics*")

(define *diagnostics-entries* '())
(define *diagnostics-source* #f)
(define *diagnostics-return* #f)
(define *diagnostics-syntax-error* #f)

(define (diagnostics-list-buffer?)
  (string=? (buffer-name (current-buffer)) diagnostics-list-buffer-name))

(define (diagnostics-live-buffer? buffer)
  (if (and buffer (member buffer (buffer-list))) #t #f))

(define (diagnostic-buffer entry) (list-ref entry 0))
(define (diagnostic-version entry) (list-ref entry 1))
(define (diagnostic-start entry) (list-ref entry 2))
(define (diagnostic-end entry) (list-ref entry 3))
(define (diagnostic-severity entry) (list-ref entry 4))
(define (diagnostic-message entry) (list-ref entry 5))
(define (diagnostic-source entry) (list-ref entry 6))
(define (diagnostic-code entry) (list-ref entry 7))

(define (diagnostic-severity-name severity)
  (cond ((= severity 1) "error")
        ((= severity 2) "warning")
        ((= severity 3) "info")
        ((= severity 4) "hint")
        (else "diagnostic")))

(define (diagnostic-single-line text)
  (string-replace (string-replace text "\n" " ") "\r" " "))

(define (diagnostic-comparator a b)
  (let ((start-a (diagnostic-start a))
        (start-b (diagnostic-start b)))
    (cond ((< start-a start-b) #t)
          ((> start-a start-b) #f)
          ((< (diagnostic-severity a) (diagnostic-severity b)) #t)
          ((> (diagnostic-severity a) (diagnostic-severity b)) #f)
          ((string<? (diagnostic-source a) (diagnostic-source b)) #t)
          ((string>? (diagnostic-source a) (diagnostic-source b)) #f)
          ((string<? (diagnostic-message a) (diagnostic-message b)) #t)
          ((string>? (diagnostic-message a) (diagnostic-message b)) #f)
          (else (< (diagnostic-end a) (diagnostic-end b))))))

(define (syntax-errors-for-buffer buffer version)
  (set! *diagnostics-syntax-error* #f)
  (with-handler
    (lambda (error)
      (set! *diagnostics-syntax-error* (value->string error))
      '())
    (map (lambda (row)
           (list buffer version
                 (vector-ref row 0) (vector-ref row 1)
                 (vector-ref row 2) (vector-ref row 3)
                 (vector-ref row 4) ""))
         (vector->list (%syntax-errors buffer)))))

(define (diagnostics-for-buffer buffer)
  (let* ((version (%buffer-version buffer))
         (rows (vector->list (%buffer-diagnostics buffer)))
         (syntax (syntax-errors-for-buffer buffer version)))
    (sort (append
            (map (lambda (row)
                   (list buffer version
                         (vector-ref row 0) (vector-ref row 1)
                         (vector-ref row 2) (vector-ref row 3)
                         (vector-ref row 4) (vector-ref row 5)))
                 rows)
            syntax)
          diagnostic-comparator)))

(define (diagnostic-location entry)
  (let ((buffer (diagnostic-buffer entry))
        (start (diagnostic-start entry)))
    (string-append (buffer-name buffer)
                   ":" (number->string (+ 1 (%buffer-char-line buffer start)))
                   ":" (number->string (+ 1 (%buffer-char-col buffer start))))))

(define (diagnostic-source-suffix entry)
  (let ((source (diagnostic-source entry))
        (code (diagnostic-code entry)))
    (cond
      ((and (string=? source "") (string=? code "")) "")
      ((string=? code "") (string-append " [" source "]"))
      ((string=? source "") (string-append " [" code "]"))
      (else (string-append " [" source " " code "]")))))

(define (diagnostic-format-line entry)
  (string-append (diagnostic-location entry)
                 ": "
                 (diagnostic-severity-name (diagnostic-severity entry))
                 ": "
                 (diagnostic-single-line (diagnostic-message entry))
                 (diagnostic-source-suffix entry)))

(define (diagnostics-list-mode)
  (set-major-mode! 'diagnostics-list-mode "Diagnostics")
  (use-local-map diagnostics-list-mode-map)
  (run-hooks 'after-change-major-mode-hook))

(define (diagnostics-show entries)
  (let ((buffer (or (find-buffer diagnostics-list-buffer-name)
                    (get-buffer-create diagnostics-list-buffer-name))))
    (set-buffer buffer)
    (diagnostics-list-mode)
    (set-buffer-edit-mode! buffer 'writable)
    (set-buffer-text! buffer "")
    (if (null? entries)
        (insert "No diagnostics")
        (insert (string-join (map diagnostic-format-line entries) "\n")))
    (set-buffer-modified! buffer #f)
    (set-buffer-edit-mode! buffer 'locked)
    (goto-char 0)
    buffer))

(define (diagnostics-list)
  (let* ((in-list (diagnostics-list-buffer?))
         (source (if in-list *diagnostics-source* (current-buffer))))
    (if (not (diagnostics-live-buffer? source))
        (begin
          (message "Diagnostics source buffer is gone")
          #f)
        (begin
          (if (not in-list)
              (set! *diagnostics-return* (cons (current-buffer) (point)))
              #f)
          (set! *diagnostics-source* source)
          (set! *diagnostics-entries* (diagnostics-for-buffer source))
          (diagnostics-show *diagnostics-entries*)
          (message (string-append
                     "Diagnostics: "
                     (number->string (length *diagnostics-entries*))
                     (if *diagnostics-syntax-error*
                         (string-append " (syntax: " *diagnostics-syntax-error* ")")
                         "")))
          *diagnostics-entries*))))

(define (diagnostic-jump entry)
  (let ((buffer (diagnostic-buffer entry)))
    (cond
      ((not (diagnostics-live-buffer? buffer))
       (message "Diagnostic buffer is gone")
       #f)
      ((not (= (diagnostic-version entry) (%buffer-version buffer)))
       (message "Diagnostics are stale; run diagnostics-list again")
       #f)
      (else
       (set-buffer buffer)
       (goto-char (diagnostic-start entry))
       (message (string-append
                  "Diagnostic: "
                  (diagnostic-severity-name (diagnostic-severity entry))
                  ": "
                  (diagnostic-single-line (diagnostic-message entry))))
       #t))))

(define (diagnostics-last entries)
  (let loop ((rest (cdr entries)) (found (car entries)))
    (if (null? rest)
        found
        (loop (cdr rest) (car rest)))))

(define (diagnostics-list-next entries line)
  (let loop ((rest entries) (index 0))
    (cond ((null? rest) (car entries))
          ((> index line) (car rest))
          (else (loop (cdr rest) (+ index 1))))))

(define (diagnostics-list-previous entries line)
  (let loop ((rest entries) (index 0) (found #f))
    (cond ((null? rest) (if found found (diagnostics-last entries)))
          ((< index line) (loop (cdr rest) (+ index 1) (car rest)))
          (else (loop (cdr rest) (+ index 1) found)))))

(define (diagnostics-next-from-point entries position)
  (let ((after (find-first
                 (lambda (entry) (> (diagnostic-start entry) position))
                 entries)))
    (if after after (car entries))))

(define (diagnostics-previous-from-point entries position)
  (let loop ((rest entries) (found #f))
    (cond ((null? rest) (if found found (diagnostics-last entries)))
          ((< (diagnostic-start (car rest)) position)
           (loop (cdr rest) (car rest)))
          (else (loop (cdr rest) found)))))

(define (next-error)
  (if (diagnostics-list-buffer?)
      (let ((entries *diagnostics-entries*))
        (if (null? entries)
            (begin (message "No diagnostics") #f)
            (diagnostic-jump
              (diagnostics-list-next entries (char-line (point))))))
      (let ((entries (diagnostics-for-buffer (current-buffer))))
        (if (null? entries)
            (begin (message "No diagnostics") #f)
            (diagnostic-jump
              (diagnostics-next-from-point entries (point)))))))

(define (previous-error)
  (if (diagnostics-list-buffer?)
      (let ((entries *diagnostics-entries*))
        (if (null? entries)
            (begin (message "No diagnostics") #f)
            (diagnostic-jump
              (diagnostics-list-previous entries (char-line (point))))))
      (let ((entries (diagnostics-for-buffer (current-buffer))))
        (if (null? entries)
            (begin (message "No diagnostics") #f)
            (diagnostic-jump
              (diagnostics-previous-from-point entries (point)))))))

(define (diagnostics-goto)
  (if (not (diagnostics-list-buffer?))
      (begin (message "Not in diagnostics list") #f)
      (let* ((line (char-line (point)))
             (entries *diagnostics-entries*))
        (if (or (< line 0) (>= line (length entries)))
            (begin (message "No diagnostic here") #f)
            (diagnostic-jump (list-ref entries line))))))

(define (diagnostics-quit)
  (let ((return *diagnostics-return*))
    (set! *diagnostics-return* #f)
    (cond
      ((and return (diagnostics-live-buffer? (car return)))
       (set-buffer (car return))
       (goto-char (cdr return)))
      (else
       (set-buffer (or (find-buffer "*scratch*")
                       (get-buffer-create "*scratch*")))))
    (message "Quit")))

(define diagnostics-list-mode-map (make-keymap))
(define-key diagnostics-list-mode-map (kbd "Enter") 'diagnostics-goto)
(define-key diagnostics-list-mode-map (kbd "n") 'next-error)
(define-key diagnostics-list-mode-map (kbd "p") 'previous-error)
(define-key diagnostics-list-mode-map (kbd "g") 'diagnostics-list)
(define-key diagnostics-list-mode-map (kbd "q") 'diagnostics-quit)

(register-command! 'diagnostics-list "List diagnostics for the current buffer." diagnostics-list)
(register-command! 'next-error "Jump to the next diagnostic." next-error)
(register-command! 'previous-error "Jump to the previous diagnostic." previous-error)
(register-command! 'diagnostics-goto "Jump to the diagnostic at point in the list." diagnostics-goto)
(register-command! 'diagnostics-quit "Return from the diagnostics list." diagnostics-quit)

(provide
  diagnostics-for-buffer diagnostics-goto diagnostics-list diagnostics-list-buffer?
  diagnostics-list-mode diagnostics-quit next-error previous-error)
