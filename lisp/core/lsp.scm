;;; lsp.scm --- language server commands.
;;; The session and the protocol live in Rust; these commands only decide when
;;; to start it and what to do with the answers.

(require "util.scm")
(require "vars.scm")
(require "hooks.scm")
(require "messages.scm")
(require "keymap.scm")
(require "buffer.scm")
(require "files.scm")
(require "modes.scm")
(require "languages.scm")
(require "diagnostics.scm")
(require "minibuffer.scm")
(require "completion.scm")
(require "imenu.scm")

(define *lsp-auto-start* (box #t))
(add-hook 'after-init-hook
          (lambda () (%lsp-set-auto-start! (if (unbox *lsp-auto-start*) #t #f))))
(add-hook 'before-event-hook
          (lambda () (%lsp-set-auto-start! (if (unbox *lsp-auto-start*) #t #f))))
(add-hook 'after-change-major-mode-hook
          (lambda () (%lsp-set-auto-start! (if (unbox *lsp-auto-start*) #t #f))))

(define (lsp-start)
  (let ((status (with-handler
                  (lambda (error) (string-append "error: " (value->string error)))
                  (%lsp-start (current-buffer)))))
    (message (string-append "LSP: " status))))

(define (lsp-stop)
  (message (string-append "LSP: " (%lsp-stop))))

(define (lsp-status)
  (message (string-append "LSP: " (%lsp-status))))

(define (lsp-capability-label value)
  (if value "yes" "no"))

(define (lsp-capabilities)
  (let ((value (with-handler
                 (lambda (error) (vector "error" (value->string error)))
                 (%lsp-capabilities (current-buffer)))))
    (if (and (> (vector-length value) 0) (string=? (vector-ref value 0) "error"))
        (message (vector-ref value 1))
        (message (string-append "LSP: encoding=" (vector-ref value 0)
                                " save=" (lsp-capability-label (vector-ref value 1))
                                " hover=" (lsp-capability-label (vector-ref value 2))
                                " definition=" (lsp-capability-label (vector-ref value 3))
                                " symbols=" (lsp-capability-label (vector-ref value 4))
                                " references=" (lsp-capability-label (vector-ref value 5))
                                " folding=" (lsp-capability-label (vector-ref value 6))
                                " completion=" (lsp-capability-label (vector-ref value 7))
                                " rename=" (lsp-capability-label (vector-ref value 8))
                                " formatting=" (lsp-capability-label (vector-ref value 9))
                                " range-formatting=" (lsp-capability-label (vector-ref value 10))
                                " code-actions=" (lsp-capability-label (vector-ref value 11))
                                " signature-help=" (lsp-capability-label (vector-ref value 12))
                                " inlay-hints=" (lsp-capability-label (vector-ref value 13))
                                " semantic-tokens=" (lsp-capability-label (vector-ref value 14))
                                " workspace-symbols=" (lsp-capability-label (vector-ref value 15))
                                " document-links=" (lsp-capability-label (vector-ref value 16)))))))

(define (lsp-configuration section)
  (with-handler
    (lambda (error)
      (message (string-append "LSP: " (value->string error)))
      #f)
    (%lsp-configuration (current-buffer) section)))

;; Generic request: METHOD plus a JSON params string. This is the extension
;; point that keeps Rust from growing one native per LSP method.
(define (lsp-request method params)
  (let ((result (with-handler
                  (lambda (error) (vector "error" (value->string error)))
                  (%task-await (%lsp-request (current-buffer) method params)))))
    (cond
      ((= (vector-length result) 2)
       (message (string-append "LSP error: " (vector-ref result 1))))
      ((and (> (vector-length result) 1) (string=? (vector-ref result 1) "error"))
       (message (string-append "LSP error: " (vector-ref result 2))))
      (else
       (message (vector-ref result 2))))
    result))

;; Both commands run the request on a task thread and await it. The await does
;; not consume input, and C-g aborts it, so a slow server no longer freezes the
;; editor without an escape.
(define (await-lsp kind)
  (with-handler
    (lambda (error) (vector kind "error" (value->string error)))
    (%task-await (%task-spawn-lsp kind (current-buffer) (point)))))

(define (lsp-goto-definition)
  (let ((result (await-lsp "definition")))
    (let ((status (vector-ref result 1)))
      (cond
        ((string=? status "ok")
         (set-buffer (vector-ref result 2))
         (set-auto-mode)
         (goto-char (vector-ref result 3))
         (message "Definition"))
        ((string=? status "none") (message "No definition"))
        ((string=? status "cancelled") (message "Definition cancelled"))
        (else (message (string-append "LSP error: " (vector-ref result 2))))))))

(define (lsp-hover)
  (let ((result (await-lsp "hover")))
    (let ((status (vector-ref result 1)))
      (cond
        ((string=? status "ok")
         (let ((text (vector-ref result 2)))
           (if (string=? text "")
               (message "No hover information")
               (message text))))
        ((string=? status "cancelled") (message "Hover cancelled"))
        (else (message (string-append "LSP error: " (vector-ref result 2))))))))

(define (await-lsp-rows kind cancelled-message)
  (let ((result (await-lsp kind)))
    (let ((status (vector-ref result 1)))
      (cond
        ((string=? status "ok") (vector->list (vector-ref result 2)))
        ((string=? status "cancelled")
         (message cancelled-message)
         #f)
        ((> (vector-length result) 2)
         (message (string-append "LSP error: " (vector-ref result 2)))
         #f)
        (else
         (message (string-append "LSP error: " status))
         #f)))))

(define (lsp-completion-candidates)
  (await-lsp-rows "completion" "Completion cancelled"))

(define (lsp-completion-apply row)
  (let ((start (vector-ref row 5))
        (end (vector-ref row 6))
        (text (vector-ref row 4)))
    (%buffer-apply-edits! (current-buffer) (list (vector start end text)))
    (message (string-append "Inserted " (vector-ref row 0)))))

(define (lsp-completion-items rows)
  (completion-dedupe-by-label
   (let loop ((index 0) (rest rows) (acc '()))
     (if (null? rest)
         (reverse acc)
         (let ((row (car rest)))
           (loop (+ index 1)
                 (cdr rest)
                 (cons (completion-item index
                                        (vector-ref row 0)
                                        (vector-ref row 1)
                                        (vector-ref row 2))
                       acc)))))))

(define (lsp-completion-select rows choice)
  (cond
    ((number? choice)
     (if (and (>= choice 0) (< choice (length rows)))
         (list-ref rows choice)
         #f))
    ((string=? choice "") #f)
    (else
     (find-first
       (lambda (row) (string=? (vector-ref row 0) choice))
       rows))))

(define (lsp-completion)
  (let* ((rows (lsp-completion-candidates)))
    (cond
      ((not rows) #f)
      ((null? rows)
       (message "No completions")
       #f)
      (else
       (let ((items (lsp-completion-items rows)))
         (cond
           ((null? items)
            (message "No completions")
            #f)
           ((null? (cdr items))
            (lsp-completion-apply
             (list-ref rows (completion-item-value (car items))))
            #t)
           (else
            (let* ((choice (completing-read-provider
                            "Completion: " ""
                            (completion-static-provider items)))
                   (row (lsp-completion-select rows choice)))
              (if row
                  (begin (lsp-completion-apply row) #t)
                  (begin (message "No completion selected") #f))))))))))

(define lsp-references-buffer-name "*References*")
(define *lsp-references-entries* '())
(define *lsp-references-source* #f)
(define *lsp-references-return* #f)

(define (lsp-references-list-buffer?)
  (string=? (buffer-name (current-buffer)) lsp-references-buffer-name))

(define (lsp-buffer-live? buffer)
  (if (and buffer (member buffer (buffer-list))) #t #f))

(define (lsp-reference-format-line row)
  (string-append (vector-ref row 0)
                 ":"
                 (number->string (vector-ref row 1))
                 "-"
                 (number->string (vector-ref row 2))))

(define (lsp-references-mode)
  (set-major-mode! 'lsp-references-mode "References")
  (use-local-map lsp-references-mode-map)
  (run-hooks 'after-change-major-mode-hook))

(define (lsp-references-show entries)
  (let ((buffer (or (find-buffer lsp-references-buffer-name)
                    (get-buffer-create lsp-references-buffer-name))))
    (set-buffer buffer)
    (lsp-references-mode)
    (set-buffer-edit-mode! buffer 'writable)
    (set-buffer-text! buffer
                      (if (null? entries)
                          "No references"
                          (string-join (map lsp-reference-format-line entries) "\n")))
    (set-buffer-modified! buffer #f)
    (set-buffer-edit-mode! buffer 'locked)
    (goto-char 0)
    buffer))

(define (lsp-references)
  (let ((rows (await-lsp-rows "references" "References cancelled")))
    (cond
      ((not rows) #f)
      ((null? rows) (message "No references") #f)
      (else
       (if (not (lsp-references-list-buffer?))
           (set! *lsp-references-return* (cons (current-buffer) (point)))
           #f)
       (set! *lsp-references-entries* rows)
       (set! *lsp-references-source* (current-buffer))
       (lsp-references-show rows)
       (message (string-append "References: "
                               (number->string (length rows))))
       rows))))

(define (lsp-references-goto)
  (if (not (lsp-references-list-buffer?))
      (begin (message "Not in references list") #f)
      (let* ((line (char-line (point)))
             (entries *lsp-references-entries*))
        (if (or (< line 0) (>= line (length entries)))
            (begin (message "No reference here") #f)
            (let* ((row (list-ref entries line))
                   (path (vector-ref row 0))
                   (start (vector-ref row 1)))
              (visit-file path)
              (set-auto-mode)
              (goto-char start)
              (message (string-append "Reference: " path))
              #t)))))

(define (lsp-references-move delta)
  (let* ((line (+ (char-line (point)) delta))
         (total (length *lsp-references-entries*)))
    (cond
      ((< line 0) (message "No previous reference"))
      ((>= line total) (message "No next reference"))
      (else (goto-char (car (line-bounds line)))))))

(define (lsp-references-next) (lsp-references-move 1))
(define (lsp-references-previous) (lsp-references-move -1))

(define (lsp-references-quit)
  (let ((return *lsp-references-return*))
    (set! *lsp-references-return* #f)
    (cond
      ((and return (lsp-buffer-live? (car return)))
       (set-buffer (car return))
       (goto-char (cdr return)))
      (else
       (set-buffer (or (find-buffer "*scratch*")
                       (get-buffer-create "*scratch*")))))
    (message "Quit")))

(define lsp-references-mode-map (make-keymap))
(define-key lsp-references-mode-map (kbd "Enter") 'lsp-references-goto)
(define-key lsp-references-mode-map (kbd "n") 'lsp-references-next)
(define-key lsp-references-mode-map (kbd "p") 'lsp-references-previous)
(define-key lsp-references-mode-map (kbd "g") 'lsp-references)
(define-key lsp-references-mode-map (kbd "q") 'lsp-references-quit)

(define (lsp-prepare-rename)
  (with-handler
    (lambda (error)
      (message (string-append "LSP error: " (value->string error)))
      (vector))
    (%lsp-prepare-rename (current-buffer) (point))))

(define (lsp-rename new-name)
  (let ((buffer (current-buffer))
        (position (point)))
    (with-handler
      (lambda (error)
        (message (string-append "LSP error: " (value->string error)))
        #f)
      (let ((summary (%lsp-rename buffer position new-name)))
        (message (string-append "Renamed: "
                                (number->string (vector-ref summary 1))
                                " edit(s) in "
                                (number->string (vector-ref summary 0))
                                " file(s)"))
        summary))))

(define (lsp-rename-interactive)
  (let* ((prepared (lsp-prepare-rename))
         (initial (if (> (vector-length prepared) 0)
                      (vector-ref prepared 2)
                      ""))
         (new-name (read-from-minibuffer "Rename to: " initial)))
    (if (string=? new-name "")
        (message "Rename cancelled")
        (lsp-rename new-name))))

(define (lsp-apply-format-edits edits)
  (if (null? edits)
      (begin (message "Already formatted") #t)
      (begin
        (%buffer-apply-edits! (current-buffer) edits)
        (message (string-append "Formatted: "
                                (number->string (length edits))
                                " edit(s)"))
        #t)))

(define (lsp-format)
  (with-handler
    (lambda (error)
      (message (string-append "LSP error: " (value->string error)))
      #f)
    (lsp-apply-format-edits (vector->list (%lsp-format (current-buffer))))))

(define (lsp-format-range start end)
  (with-handler
    (lambda (error)
      (message (string-append "LSP error: " (value->string error)))
      #f)
    (lsp-apply-format-edits
      (vector->list (%lsp-format-range (current-buffer) start end)))))

(define (lsp-format-range-interactive)
  (let ((bounds (region)))
    (if (not bounds)
        (message "No region")
        (lsp-format-range (car bounds) (car (cdr bounds))))))

(define (lsp-show-diagnostics)
  (diagnostics-list))

;; LSP-first sources for the generic fold/symbol consumers. Returning #f lets
;; languages.scm fall back to its tree-sitter source.
(define (lsp-supports? method)
  (with-handler (lambda (error) #f)
                (%lsp-supports? (current-buffer) method)))

(define (lsp-folds-source)
  (if (lsp-supports? "textDocument/foldingRange")
      (with-handler
        (lambda (error)
          (message (string-append "LSP: " (value->string error)))
          #f)
        (vector->list (%lsp-folds (current-buffer))))
      #f))

(define (lsp-symbols-source)
  (if (lsp-supports? "textDocument/documentSymbol")
      (with-handler
        (lambda (error)
          (message (string-append "LSP: " (value->string error)))
          #f)
        (vector->list (%lsp-symbols (current-buffer))))
      #f))

(define (lsp-symbol-at-source position)
  (if (lsp-supports? "textDocument/documentSymbol")
      (with-handler
        (lambda (error)
          (message (string-append "LSP: " (value->string error)))
          #f)
        (%lsp-symbol-at (current-buffer) position))
      #f))

(define (lsp-imenu-symbols-source buffer)
  (with-handler
    (lambda (error) (vector "error" (value->string error)))
    (let ((capabilities (%lsp-capabilities buffer)))
      (if (vector-ref capabilities 4)
          (vector "task" (%task-spawn-lsp "symbols" buffer 0))
          (vector "error"
                  "server does not support textDocument/documentSymbol")))))

(set-lsp-folds-source! lsp-folds-source)
(set-lsp-symbols-source! lsp-symbols-source)
(set-lsp-symbol-at-source! lsp-symbol-at-source)
(set-imenu-symbols-source! lsp-imenu-symbols-source)

(register-command! 'lsp-start "Start the language server for this project." lsp-start)
(register-command! 'lsp-stop "Stop the language server." lsp-stop)
(register-command! 'lsp-status "Show the language server status." lsp-status)
(register-command! 'lsp-capabilities "Show negotiated server capabilities." lsp-capabilities)
(register-command! 'lsp-request "Send a generic LSP request (method, JSON params)." lsp-request)
(register-command! 'lsp-goto-definition "Jump to the definition at point." lsp-goto-definition)
(register-command! 'lsp-hover "Show hover information at point." lsp-hover)
(register-command! 'lsp-completion "Complete at point using the language server." lsp-completion)
(register-command! 'lsp-references "List references at point." lsp-references)
(register-command! 'lsp-rename "Rename the symbol at point." lsp-rename-interactive)
(register-command! 'lsp-format "Format the current buffer." lsp-format)
(register-command! 'lsp-format-range "Format the current region." lsp-format-range-interactive)
(register-command! 'lsp-show-diagnostics "Show diagnostics for this buffer."
                   lsp-show-diagnostics)

(provide
  *lsp-auto-start* lsp-capabilities lsp-completion lsp-completion-apply
  lsp-completion-candidates lsp-completion-items lsp-completion-select
  lsp-configuration lsp-format lsp-format-range
  lsp-goto-definition lsp-hover lsp-imenu-symbols-source lsp-prepare-rename
  lsp-references lsp-references-goto lsp-references-list-buffer?
  lsp-references-quit lsp-rename
  lsp-rename-interactive lsp-request lsp-show-diagnostics lsp-start lsp-status lsp-stop)
