;;; imenu.scm --- outline buffer backed by LSP documentSymbol rows.

(require "util.scm")
(require "vars.scm")
(require "messages.scm")
(require "hooks.scm")
(require "keymap.scm")
(require "buffer.scm")
(require "modes.scm")
(require "window.scm")

(define imenu-buffer-name "*Imenu*")
(define *imenu-rows* '())
(define *imenu-source* #f)
(define *imenu-return* #f)
(define *imenu-symbols-source* #f)
(define document-symbol-unsupported
  "server does not support textDocument/documentSymbol")

(define (set-imenu-symbols-source! source)
  (set! *imenu-symbols-source* source))

(define (imenu-symbols-source)
  *imenu-symbols-source*)

(define (imenu-live-buffer? buffer)
  (if (and buffer (member buffer (buffer-list))) #t #f))

(define (imenu-buffer?)
  (string=? (buffer-name (current-buffer)) imenu-buffer-name))

(define (imenu-clamp-position position limit)
  (min (max position 0) limit))

(define (imenu-clamp-line line total)
  (if (<= total 0)
      0
      (min (max line 0) (- total 1))))

(define (imenu-line-text row)
  (string-append (replicate "  " (vector-ref row 6))
                 (vector-ref row 0)
                 "  "
                 (vector-ref row 1)))

(define (imenu-row-target row)
  (let ((selection (vector-ref row 4))
        (start (vector-ref row 2)))
    (if (>= selection 0) selection start)))

(define (imenu-error-message error)
  (cond
    ((string=? error "no language server")
     "Imenu: no language server")
    ((string=? error document-symbol-unsupported)
     (string-append "Imenu: " document-symbol-unsupported))
    ((string=? error "Interrupted by user")
     "Imenu: cancelled")
    (else
     (string-append "Imenu: " error))))

(define (imenu-await-task id)
  (with-handler
    (lambda (error) (vector "symbols" "error" (value->string error)))
    (%task-await id)))

(define (imenu-accept-result buffer version result)
  (let ((status (vector-ref result 1)))
    (cond
      ((string=? status "cancelled")
       (message "Imenu: cancelled")
       #f)
      ((string=? status "error")
       (message (imenu-error-message (vector-ref result 2)))
       #f)
      ((not (imenu-live-buffer? buffer))
       (message "Imenu: source buffer is gone")
       #f)
      ((not (= version (%buffer-version buffer)))
       (message "Imenu: buffer changed; stale symbols discarded")
       #f)
      (else
       (let ((rows (vector->list (vector-ref result 2))))
         (if (null? rows)
             (begin (message "Imenu: no symbols") #f)
             rows))))))

(define (imenu-fetch-rows buffer)
  (cond
    ((not *imenu-symbols-source*)
     (message "Imenu: no language server")
     #f)
    (else
     (let* ((version (%buffer-version buffer))
            (started (with-handler
                       (lambda (error) (vector "error" (value->string error)))
                       (*imenu-symbols-source* buffer))))
       (cond
         ((not (vector? started))
          (message "Imenu: invalid symbol list")
          #f)
         ((string=? (vector-ref started 0) "error")
          (message (imenu-error-message (vector-ref started 1)))
          #f)
         ((string=? (vector-ref started 0) "task")
          (let ((result (imenu-await-task (vector-ref started 1))))
            (imenu-accept-result buffer version result)))
         (else
          (message "Imenu: invalid symbol list")
          #f))))))

(define (imenu-mode)
  (set-major-mode! 'imenu-mode "Imenu")
  (use-local-map imenu-mode-map)
  (run-hooks 'after-change-major-mode-hook))

(define (imenu-show rows line)
  (let* ((buffer (or (find-buffer imenu-buffer-name)
                     (get-buffer-create imenu-buffer-name)))
         (window (selected-window))
         (next-line (imenu-clamp-line line (length rows)))
         (text (string-join (map imenu-line-text rows) "\n")))
    (set-buffer buffer)
    (imenu-mode)
    (set-buffer-edit-mode! buffer 'writable)
    (set-buffer-text! buffer text)
    (set-buffer-modified! buffer #f)
    (set-buffer-edit-mode! buffer 'locked)
    (goto-char (imenu-clamp-position
                 (car (line-bounds next-line))
                 (buffer-size buffer)))
    (%set-window-buffer! window buffer)
    (%select-window! window)
    buffer))

(define (imenu)
  (let* ((in-list (imenu-buffer?))
         (source (if in-list *imenu-source* (current-buffer))))
    (cond
      ((not (imenu-live-buffer? source))
       (message "Imenu: source buffer is gone")
       #f)
      (else
       (let ((line (if in-list (char-line (point)) 0))
             (rows (imenu-fetch-rows source)))
         (if (not rows)
             #f
             (begin
               (if (not in-list)
                   (let ((window (selected-window)))
                     (set! *imenu-return*
                           (list source (point) window (%window-start window))))
                   #f)
               (set! *imenu-source* source)
               (set! *imenu-rows* rows)
               (imenu-show rows line)
               (message (string-append "Imenu: "
                                       (number->string (length rows))
                                       " symbol(s)"))
               rows)))))))

(define (imenu-refresh)
  (if (imenu-buffer?)
      (imenu)
      (begin (message "Not in imenu") #f)))

(define (imenu-goto)
  (if (not (imenu-buffer?))
      (begin (message "Not in imenu") #f)
      (let* ((line (char-line (point)))
             (rows *imenu-rows*))
        (cond
          ((or (< line 0) (>= line (length rows)))
           (message "No symbol here")
           #f)
          ((not (imenu-live-buffer? *imenu-source*))
           (message "Imenu: source buffer is gone")
           #f)
          (else
           (let* ((row (list-ref rows line))
                  (source *imenu-source*)
                  (target (imenu-clamp-position (imenu-row-target row)
                                                (buffer-size source)))
                  (window (selected-window)))
             (%set-window-buffer! window source)
             (%select-window! window)
             (set-buffer source)
             (goto-char target)
             (message (string-append "Imenu: " (vector-ref row 0)))
             #t))))))

(define (imenu-move delta)
  (let* ((line (+ (char-line (point)) delta))
         (total (length *imenu-rows*)))
    (cond
      ((< line 0) (message "No previous symbol"))
      ((>= line total) (message "No next symbol"))
      (else (goto-char (car (line-bounds line)))))))

(define (imenu-next) (imenu-move 1))
(define (imenu-previous) (imenu-move -1))

(define (imenu-quit)
  (if (not (imenu-buffer?))
      (begin (message "Not in imenu") #f)
      (let ((return *imenu-return*))
        (set! *imenu-return* #f)
        (let ((source (and return (car return)))
              (position (and return (list-ref return 1)))
              (window (and return (list-ref return 2)))
              (start (and return (list-ref return 3))))
          (cond
            ((and source (imenu-live-buffer? source))
             (let ((target-window (if (and window (member window (window-list)))
                                      window
                                      (selected-window))))
               (%set-window-buffer! target-window source)
               (%select-window! target-window)
               (if (and start (<= start (buffer-size source)))
                   (%set-window-start! target-window start)
                   #f)
               (set-buffer source)
               (goto-char (imenu-clamp-position
                            (if position position 0)
                            (buffer-size source)))
               (message "Quit")
               #t))
            (else
             (set-buffer (or (find-buffer "*scratch*")
                             (get-buffer-create "*scratch*")))
             (message "Quit")
             #t))))))

(define imenu-mode-map (make-keymap))
(define-key imenu-mode-map (kbd "Enter") 'imenu-goto)
(define-key imenu-mode-map (kbd "n") 'imenu-next)
(define-key imenu-mode-map (kbd "Down") 'imenu-next)
(define-key imenu-mode-map (kbd "p") 'imenu-previous)
(define-key imenu-mode-map (kbd "Up") 'imenu-previous)
(define-key imenu-mode-map (kbd "g") 'imenu-refresh)
(define-key imenu-mode-map (kbd "q") 'imenu-quit)

(register-command! 'imenu "Show an outline of the current buffer's symbols." imenu)
(register-command! 'imenu-refresh "Refresh the *Imenu* outline." imenu-refresh)
(register-command! 'imenu-goto "Jump to the symbol at point in *Imenu*." imenu-goto)
(register-command! 'imenu-next "Move to the next symbol in *Imenu*." imenu-next)
(register-command! 'imenu-previous "Move to the previous symbol in *Imenu*." imenu-previous)
(register-command! 'imenu-quit "Return from *Imenu* to the previous buffer." imenu-quit)

(provide
  document-symbol-unsupported imenu imenu-accept-result imenu-buffer? imenu-buffer-name imenu-error-message
  imenu-goto imenu-line-text imenu-mode imenu-mode-map imenu-next imenu-previous
  imenu-quit imenu-refresh imenu-row-target imenu-symbols-source
  set-imenu-symbols-source!)
