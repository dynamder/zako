;;; commands.scm --- the v1 command set and the per-event dispatcher.

(require "util.scm")
(require "vars.scm")
(require "messages.scm")
(require "keymap.scm")
(require "buffer.scm")
(require "window.scm")
(require "undo.scm")
(require "files.scm")
(require "modes.scm")
(require "minibuffer.scm")

(define *running* (box #t))
(define (running?) (unbox *running*))
(define (set-running! value) (set-box! *running* value))

(define *kill-ring* (box ""))
(define (kill-ring) (unbox *kill-ring*))
(define (set-kill-ring! value) (set-box! *kill-ring* value))

(define *mark-active* (box #f))
(define (set-mark-active! value) (set-box! *mark-active* value))

(define (zako-quit)
  (set-running! #f)
  (%quit!))

(define (run-command command)
  (undo-boundary)
  (clear-echo)
  (let ((function (command-lookup command)))
    (if function
        (with-handler
          (lambda (error)
            (minibuffer-finish)
            (let ((text (value->string error)))
              (if (string=? text "Quit")
                  (message "Quit")
                  (error-message (string-append "Error: " text)))))
          (function))
        (message (string-append "Unknown command: " (value->string command))))))

(define (self-insert-key key)
  (let ((character (%key-char key)))
    (if (string=? character "")
        #f
        (begin
          (cond
            ((and (minor-mode-enabled? 'electric-pair-mode)
                  (electric-pair-close-skip? character))
             (%buffer-move-graphemes! (current-buffer) 1))
            ((minor-mode-enabled? 'electric-pair-mode)
             (electric-pair-insert-char character))
            (else
             (insert character)))
          #t))))

(define (handle-key key)
  (clear-echo)
  (cond
    ((and (not (null? (key-prefix)))
          (or (string=? key "C-g") (string=? key "Esc")))
     (set-key-prefix! '())
     (message "Quit"))
    (else
      (let* ((sequence (append (key-prefix) (list key)))
             (key-string (key-sequence-string sequence))
             (command (lookup-key-exact key-string)))
        (cond
          (command
           (set-key-prefix! '())
           (run-command command))
          ((key-prefix? key-string)
           (set-key-prefix! sequence)
           (message (string-append key-string " -")))
          (else
           (let ((was-prefix (not (null? (key-prefix)))))
             (set-key-prefix! '())
             (if (and (not was-prefix) (self-insert-key key))
                 #t
                 (message (string-append key-string " is undefined"))))))))))

(define (handle-event event)
  (let ((kind (vector-ref event 0)))
    (cond
      ((string=? kind "key") (handle-key (vector-ref event 1)))
      ((string=? kind "resize")
       (%resize-frame! (vector-ref event 1) (vector-ref event 2)))
      ((string=? kind "paste")
       (undo-boundary)
       (clear-echo)
       (insert (vector-ref event 1)))
      ((string=? kind "quit") (zako-quit))
      ((string=? kind "interrupt") (message "Quit"))
      ((string=? kind "focus") #f)
      ((string=? kind "mouse") #f)
      (else #f))))

;; --- structural navigation ------------------------------------------------
;; Grammar-agnostic: positions come from the syntax tree, so a new major mode
;; inherits these commands without new Rust code.

(define (forward-node)
  (let ((position (%tree-forward-node (current-buffer) (point))))
    (if (= position (point))
        (message "No next node")
        (goto-char position))))

(define (backward-node)
  (let ((position (%tree-backward-node (current-buffer) (point))))
    (if (= position (point))
        (message "No previous node")
        (goto-char position))))

(define (up-node)
  (let ((range (%tree-node-parent (current-buffer) (point))))
    (if (= (vector-length range) 0)
        (message "No enclosing node")
        (goto-char (vector-ref range 0)))))

(define (mark-node)
  (let ((range (%tree-node-range (current-buffer) (point))))
    (if (= (vector-length range) 0)
        (message "No node at point")
        (begin
          (%set-buffer-mark! (current-buffer) (vector-ref range 0))
          (set-mark-active! #t)
          (goto-char (vector-ref range 1))
          (message "Marked node")))))

(define (describe-node)
  (let* ((buffer (current-buffer))
         (kind (%tree-node-kind buffer (point)))
         (range (%tree-node-range buffer (point))))
    (if (or (string=? kind "") (= (vector-length range) 0))
        (message "No node at point")
        (message (string-append kind
                                " "
                                (number->string (vector-ref range 0))
                                "-"
                                (number->string (vector-ref range 1)))))))

;; --- movement -------------------------------------------------------------

(define (forward-char)
  (%buffer-move-graphemes! (current-buffer) 1))

(define (backward-char)
  (%buffer-move-graphemes! (current-buffer) -1))

(define (next-line)
  (%buffer-move-vertical! (current-buffer) 1))

(define (previous-line)
  (%buffer-move-vertical! (current-buffer) -1))

(define (beginning-of-line)
  (%buffer-beginning-of-line! (current-buffer)))

(define (end-of-line)
  (%buffer-end-of-line! (current-buffer)))

(define (forward-word)
  (%buffer-move-word! (current-buffer) 1))

(define (backward-word)
  (%buffer-move-word! (current-buffer) -1))

(define (beginning-of-buffer)
  (goto-char 0))

(define (end-of-buffer)
  (goto-char (point-max)))

(define (scroll-up)
  (%scroll-window! (%selected-window) 1))

(define (scroll-down)
  (%scroll-window! (%selected-window) -1))

(define (recenter-top-bottom)
  (recenter))

;; --- editing --------------------------------------------------------------

(define (delete-char)
  (if (%buffer-delete-forward! (current-buffer))
      #t
      (message "End of buffer")))

(define (delete-backward-char)
  (if (and (minor-mode-enabled? 'electric-pair-mode)
           (electric-pair-delete-backward))
      #t
      (if (%buffer-delete-backward! (current-buffer))
          #t
          (message "Beginning of buffer"))))

(define (indent-line)
  (let ((function (indent-line-function)))
    (if function (function) #f)))

(define (closing-delimiter-at-point?)
  (let ((state (%parse-partial-sexp (current-buffer) (point))))
    (and (not (vector-ref state 2))
         (not (vector-ref state 3))
         (let ((next (buffer-char-at (point))))
           (or (string=? next ")") (string=? next "]"))))))

(define (body-indent-column-at-point)
  (let* ((state (%parse-partial-sexp (current-buffer) (point)))
         (open (vector-ref state 1)))
    (if (< open 0)
        0
        (+ (%buffer-display-col (current-buffer) open) 2))))

(define (insert-newline-before-close)
  ;; Keep the already-inserted closing delimiter at the end of the new line
  ;; and place point at the body column, before it. Typing the body then
  ;; leaves the closing paren where electric-pair put it.
  (let ((column (body-indent-column-at-point)))
    (insert "\n")
    (insert (make-string column #\space))))

(define (newline)
  (cond
    ((and (indent-line-function)
          (minor-mode-enabled? 'electric-indent-mode)
          (closing-delimiter-at-point?))
     (insert-newline-before-close))
    (else
     (insert "\n")
     (if (and (indent-line-function)
              (minor-mode-enabled? 'electric-indent-mode))
         (indent-line)))))

(define (newline-and-indent)
  (if (closing-delimiter-at-point?)
      (insert-newline-before-close)
      (begin
        (insert "\n")
        (if (indent-line-function)
            (indent-line)))))

(define (indent-for-tab-command)
  (if (indent-line-function)
      (indent-line)
      (insert "\t")))

(define (set-mark-command)
  (%set-buffer-mark! (current-buffer) (point))
  (set-mark-active! #t)
  (message "Mark set"))

(define (kill-region)
  (let ((bounds (region)))
    (if bounds
        (let ((start (car bounds)) (end (car (cdr bounds))))
          (set-kill-ring! (buffer-substring start end))
          (delete-region start end)
          (%clear-buffer-mark! (current-buffer))
          (message "Killed region"))
        (message "No mark set"))))

(define (copy-region)
  (let ((bounds (region)))
    (if bounds
        (let ((start (car bounds)) (end (car (cdr bounds))))
          (set-kill-ring! (buffer-substring start end))
          (message "Saved region"))
        (message "No mark set"))))

(define (yank)
  (insert (kill-ring)))

(define (kill-line)
  (let* ((line (current-line-index))
         (bounds (line-bounds line))
         (end (car (cdr bounds)))
         (start (point)))
    (cond
      ((< start end)
       (set-kill-ring! (buffer-substring start end))
       (delete-region start end))
      ((< start (point-max))
       (delete-region start (+ start 1)))
      (else (message "End of buffer")))))

(define (open-line)
  (insert "\n"))

;; --- files / buffers ------------------------------------------------------

(define (find-file-command)
  (let ((path (read-from-minibuffer "Find file: " "")))
    (if (string=? path "")
        (message "Cancelled")
        (begin
          (visit-file path)
          (set-auto-mode)
          (message (string-append "Opened " (buffer-name (current-buffer))))))))

(define (write-file-command)
  (let* ((buffer (current-buffer))
         (file (buffer-file-name buffer))
         (path (read-from-minibuffer "Write file: " "")))
    (if (string=? path "")
        (message "Cancelled")
        (begin
          (save-buffer-to-file path)
          ;; Saving a new buffer as `foo.scm` should switch it to scm-mode,
          ;; but never override a mode the user already chose.
          (if (eq? (major-mode) 'fundamental-mode)
              (set-auto-mode)
              #f)))))

(define (save-buffer-command)
  (if (save-current-buffer)
      #t
      (write-file-command)))

(define (insert-file-command)
  (let ((path (read-from-minibuffer "Insert file: " "")))
    (if (string=? path "")
        (message "Cancelled")
        (insert-file-contents path))))

(define (switch-to-buffer-command)
  (let ((name (completing-read "Switch to buffer: " "" (buffer-names))))
    (if (string=? name "")
        (message "Cancelled")
        (let* ((existing (find-buffer name))
               (buffer (or existing (get-buffer-create name))))
          (set-buffer buffer)
          (if (not existing)
              (maybe-set-auto-mode-for-name))
          (message (string-append "Switched to " (buffer-name buffer)))))))

(define (kill-buffer-command)
  (let* ((current (current-buffer))
         (name (completing-read "Kill buffer: " "" (buffer-names)))
         (buffer (find-buffer name)))
    (cond
      ((string=? name "") (message "Cancelled"))
      ((or (not buffer) (equal? name (buffer-name current)))
       (if (equal? name (buffer-name current))
           (begin (kill-buffer-object current)
                  (message (string-append "Killed " name)))
           (message (string-append "No buffer: " name))))
      (else
        (kill-buffer-object buffer)
        (message (string-append "Killed " name))))))

(define (modified-buffers)
  (filter (lambda (buffer) (buffer-modified? buffer)) (buffer-list)))

(define (save-buffer-object buffer)
  (if (buffer-file-name buffer)
      (begin
        (%buffer-save! buffer)
        (message (string-append "Wrote " (buffer-file-name buffer)))
        #t)
      (let ((path (read-from-minibuffer
                   (string-append "Save buffer " (buffer-name buffer) " to file: ")
                   "")))
        (if (string=? path "")
            (begin
              (message "No file name; quit canceled")
              #f)
            (begin
              (%buffer-save-as! buffer (expand-file-name path))
              (message (string-append "Wrote " path))
              #t)))))

(define (save-modified-buffers)
  (let loop ((buffers (modified-buffers)))
    (cond
      ((null? buffers) #t)
      ((save-buffer-object (car buffers)) (loop (cdr buffers)))
      (else #f))))

(define (save-buffers-kill-emacs)
  (let ((dirty (modified-buffers)))
    (if (null? dirty)
        (zako-quit)
        (let ((answer (read-from-minibuffer "Save modified buffers? (y/n) " "")))
          (if (string-prefix? "y" answer)
              (if (save-modified-buffers)
                  (zako-quit)
                  (message "Quit canceled"))
              (zako-quit))))))

;; --- windows --------------------------------------------------------------

(define (delete-other-windows)
  (let ((current (selected-window)))
    (let loop ((windows (window-list)))
      (cond
        ((null? windows) #t)
        ((equal? (car windows) current) (loop (cdr windows)))
        (else
          (%delete-window (car windows))
          (loop (cdr windows)))))))

;; --- evaluate / extend ----------------------------------------------------

(define (eval-last-sexp)
  (let* ((buffer (current-buffer))
         (position (point))
         (result (%buffer-sexp-before buffer position)))
    (if (vector-ref result 0)
        (let ((text (vector-ref result 1))
              (start (vector-ref result 2)))
          (with-handler
            (lambda (error)
              (error-message
               (string-append "Eval error at line "
                              (number->string (line-number-at-pos start))
                              ": "
                              (value->string error))))
            (let ((value (eval (read (open-input-string text)))))
              (message (string-append "=> " (value->string value))))))
        (message "No sexp before point"))))

(define (execute-extended-command)
  (let ((name (completing-read "M-x " "" (command-names))))
    (cond
      ((string=? name "") (message "Quit"))
      (else
        (let ((symbol (string->symbol name)))
          (if (command-lookup symbol)
              (run-command symbol)
              (message (string-append "No command: " name))))))))

(define (load-file-command)
  (let* ((current (buffer-file-name (current-buffer)))
         (path (read-from-minibuffer "Load file: " (if current current ""))))
    (if (string=? path "")
        (message "Cancelled")
        (load-scheme-file path))))

(define (keyboard-quit)
  (set-key-prefix! '())
  (message "Quit"))

(define (view-messages)
  (let ((buffer (get-buffer-create "*messages*")))
    (set-buffer buffer)
    (delete-region 0 (point-max))
    (insert (string-join (reverse (messages-list)) "\n"))
    (goto-char 0)
    (message "Viewing *messages*")))

;; --- command registration -------------------------------------------------

;; The command table stores symbols and resolves them at call time, so every
;; registered name needs a top-level binding. A few commands intentionally
;; keep an internal helper name; alias them to their Emacs-ish name.
(define move-beginning-of-line beginning-of-line)
(define move-end-of-line end-of-line)
(define move-beginning-of-buffer beginning-of-buffer)
(define move-end-of-buffer end-of-buffer)
(define find-file find-file-command)
(define save-buffer save-buffer-command)
(define write-file write-file-command)
(define switch-to-buffer switch-to-buffer-command)

;; These names are both commands and path/buffer helpers in existing Scheme
;; code, so accept an optional argument as well as the interactive form.
(define (insert-file . args)
  (if (null? args)
      (insert-file-command)
      (insert-file-contents (car args))))
(define (kill-buffer . args)
  (if (null? args)
      (kill-buffer-command)
      (kill-buffer-object (car args))))
(define (load-file . args)
  (if (null? args)
      (load-file-command)
      (load-scheme-file (car args))))

;; The helper functions above already implement the commands; register them
;; under Emacs-ish names instead of redefining (which would recurse).
(register-command! 'forward-char "Move point one grapheme forward." forward-char)
(register-command! 'backward-char "Move point one grapheme backward." backward-char)
(register-command! 'next-line "Move to the next visual line." next-line)
(register-command! 'previous-line "Move to the previous visual line." previous-line)
(register-command! 'move-beginning-of-line "Move to line start." beginning-of-line)
(register-command! 'move-end-of-line "Move to line end." end-of-line)
(register-command! 'forward-word "Move forward by one word." forward-word)
(register-command! 'backward-word "Move backward by one word." backward-word)
(register-command! 'move-beginning-of-buffer "Move to buffer start." beginning-of-buffer)
(register-command! 'move-end-of-buffer "Move to buffer end." end-of-buffer)
(register-command! 'scroll-up "Scroll forward a screenful." scroll-up)
(register-command! 'scroll-down "Scroll backward a screenful." scroll-down)
(register-command! 'recenter "Centre point in the window." recenter-top-bottom)
(register-command! 'delete-char "Delete the grapheme at point." delete-char)
(register-command! 'delete-backward-char "Delete the grapheme before point." delete-backward-char)
(register-command! 'newline "Insert a newline." newline)
(register-command! 'newline-and-indent "Insert a newline and indent." newline-and-indent)
(register-command! 'indent-for-tab-command "Indent the current line." indent-for-tab-command)
(register-command! 'set-mark-command "Set the mark at point." set-mark-command)
(register-command! 'kill-region "Kill the active region." kill-region)
(register-command! 'copy-region "Copy the active region." copy-region)
(register-command! 'yank "Insert the last killed text." yank)
(register-command! 'kill-line "Kill to end of line." kill-line)
(register-command! 'open-line "Insert a newline at point." open-line)
(register-command! 'undo "Undo the last change." undo)
(register-command! 'redo "Redo the last undone change." redo)
(register-command! 'find-file "Visit a file." find-file-command)
(register-command! 'save-buffer "Save the current buffer." save-buffer-command)
(register-command! 'write-file "Write the current buffer to a new file." write-file-command)
(register-command! 'insert-file "Insert a file at point." insert-file-command)
(register-command! 'switch-to-buffer "Switch to another buffer." switch-to-buffer-command)
(register-command! 'kill-buffer "Kill a buffer." kill-buffer-command)
(register-command! 'save-buffers-kill-emacs "Save and exit zako." save-buffers-kill-emacs)
(register-command! 'split-window-below "Split the selected window above/below." split-window-below)
(register-command! 'split-window-right "Split the selected window side by side." split-window-right)
(register-command! 'other-window "Select the next window." other-window)
(register-command! 'delete-window "Delete the selected window." delete-window)
(register-command! 'delete-other-windows "Delete all other windows." delete-other-windows)
(register-command! 'eval-last-sexp "Evaluate the sexp before point." eval-last-sexp)
(register-command! 'execute-extended-command "Read a command name and run it." execute-extended-command)
(register-command! 'load-file "Load a Scheme file." load-file-command)
(register-command! 'keyboard-quit "Cancel the current prefix or command." keyboard-quit)
(register-command! 'view-messages "Show the *messages* log." view-messages)

(provide
  backward-char backward-word copy-region delete-backward-char delete-char
  delete-other-windows eval-last-sexp execute-extended-command find-file
  backward-node describe-node forward-char forward-node forward-word
  handle-event handle-key indent-for-tab-command mark-node up-node
  insert-file keyboard-quit kill-buffer kill-line kill-region
  move-beginning-of-buffer move-beginning-of-line move-end-of-buffer
  move-end-of-line newline newline-and-indent next-line previous-line
  run-command running? save-buffer save-buffers-kill-emacs scroll-down
  scroll-up set-kill-ring! set-mark-active! set-mark-command set-running!
  switch-to-buffer write-file yank)
