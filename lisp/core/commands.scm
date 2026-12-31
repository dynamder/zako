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
(require "events.scm")
(require "minibuffer.scm")
(require "completion.scm")
(require "kill-ring.scm")
(require "virtuals.scm")
(require "dish.scm")

(define *running* (box #t))
(define (running?) (unbox *running*))
(define (set-running! value) (set-box! *running* value))

(define *this-command* (box #f))
(define *last-command* (box #f))

(define (this-command) (unbox *this-command*))
(define (last-command) (unbox *last-command*))

;; Programmatic command invocation (tests, init scripts) can set the history
;; directly when it needs consecutive commands to be recognized as such.
(define (record-command! command)
  (set-box! *this-command* command)
  (set-box! *last-command* command)
  command)

(define (zako-quit)
  (%quit!)
  (set-running! #f))

(define (run-command command)
  (if (yank-pop-command? command) #f (undo-boundary))
  (clear-echo)
  (set-box! *this-command* command)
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
        (message (string-append "Unknown command: " (value->string command))))
    ;; `execute-extended-command` runs its choice through `run-command`, so the
    ;; inner command has already replaced `this-command`; keep that one.
    (set-box! *last-command* (this-command))))

(define (self-insert character)
  (cond
    ((and (minor-mode-enabled? 'electric-pair-mode)
          (electric-pair-close-skip? character))
     (%buffer-move-graphemes! (current-buffer) 1))
    ((minor-mode-enabled? 'electric-pair-mode)
     (electric-pair-insert-char character))
    (else
     (insert character))))

(define (self-insert-key key)
  (let ((character (%key-char key)))
    (cond
      ((string=? character "") #f)
      ((buffer-read-only? (current-buffer))
       (message (buffer-protection-message (current-buffer)))
       #t)
      (else
       (begin
         ;; A run of self-inserts shares one undo group; the first character
         ;; after another command starts a fresh group.
         (if (not (eq? (last-command) 'self-insert-command))
             (undo-boundary))
         (self-insert character)
         (record-command! 'self-insert-command)
         #t)))))

(define (clear-mark-if-set)
  (if (mark) (%clear-buffer-mark! (current-buffer)) #f))

(define (handle-key key)
  (clear-echo)
  (cond
    ((and (not (null? (key-prefix)))
          (or (string=? key "C-g") (string=? key "Esc")))
     (set-key-prefix! '())
     (clear-mark-if-set)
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
      ((string=? kind "key")
       (if (key-triggers-command? event)
           (handle-key (vector-ref event 1))
           #f))
      ((string=? kind "resize")
       (%resize-frame! (vector-ref event 1) (vector-ref event 2)))
      ((string=? kind "paste")
       (if (buffer-read-only? (current-buffer))
           (message (buffer-protection-message (current-buffer)))
           (begin
             (undo-boundary)
             (clear-echo)
             (insert (vector-ref event 1))
             (record-command! 'paste))))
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

;; Cross-region movement: compute the move in display space and switch to the
;; region the target belongs to. Bound under C-c v.
(define (forward-char-cross-region)
  (%buffer-move-graphemes-display! (current-buffer) 1))

(define (backward-char-cross-region)
  (%buffer-move-graphemes-display! (current-buffer) -1))

(define (next-line-cross-region)
  (%buffer-move-vertical-display! (current-buffer) 1))

(define (previous-line-cross-region)
  (%buffer-move-vertical-display! (current-buffer) -1))

(define (forward-word-cross-region)
  (%buffer-move-word-display! (current-buffer) 1))

(define (backward-word-cross-region)
  (%buffer-move-word-display! (current-buffer) -1))

(define (toggle-point-region)
  (if (%toggle-point-region! (current-buffer))
      #t
      (message "No other region at point")))

(define (beginning-of-buffer)
  (goto-char 0))

(define (end-of-buffer)
  (goto-char (point-max)))

(define (scroll-up)
  (%scroll-window! (%selected-window) 1))

(define (scroll-down)
  (%scroll-window! (%selected-window) -1))

(define *recenter-position* (box 'middle))

(define (recenter-position-next position)
  (cond
    ((eq? position 'middle) 'top)
    ((eq? position 'top) 'bottom)
    (else 'middle)))

(define (recenter-to position)
  (let* ((window (selected-window))
         (rows (%window-body-height window)))
    (if (= rows 0)
        #f
        (let* ((line (char-line (point)))
               (offset (cond
                         ((eq? position 'top) 0)
                         ((eq? position 'bottom) (- rows 1))
                         (else (quotient rows 2))))
               (target (max 0 (- line offset))))
          (%set-window-start! window (car (line-bounds target)))
          position))))

(define (recenter-top-bottom)
  (let ((position (if (eq? (last-command) 'recenter)
                      (recenter-position-next (unbox *recenter-position*))
                      'middle)))
    (set-box! *recenter-position* position)
    (recenter-to position)))

;; --- editing --------------------------------------------------------------

(define (ensure-writable buffer)
  (if (buffer-read-only? buffer)
      (error (buffer-protection-message buffer))
      #t))

(define (ensure-region-writable buffer region)
  (if region
      (if (buffer-virtual-writable? buffer)
          #t
          (error (buffer-protection-message buffer)))
      (ensure-writable buffer)))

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
  (if (point-region (current-buffer))
      (insert "\n")
      (cond
        ((and (indent-line-function)
              (minor-mode-enabled? 'electric-indent-mode)
              (closing-delimiter-at-point?))
         (insert-newline-before-close))
        (else
         (insert "\n")
         (if (and (indent-line-function)
                  (minor-mode-enabled? 'electric-indent-mode))
             (indent-line))))))

(define (newline-and-indent)
  (if (point-region (current-buffer))
      (insert "\n")
      (if (closing-delimiter-at-point?)
          (insert-newline-before-close)
          (begin
            (insert "\n")
            (if (indent-line-function)
                (indent-line))))))

(define (indent-for-tab-command)
  (if (indent-line-function)
      (indent-line)
      (insert "\t")))

(define (set-mark-command)
  (%set-buffer-mark! (current-buffer) (point))
  (message "Mark set"))

(define (kill-store text direction)
  (if (eq? (last-command) 'kill-region)
      (kill-append text (eq? direction 'backward))
      (kill-new text)))

;; Emacs normalizes `this-command` after every kill; the command loop then
;; exposes it as `kill-region` to the next command, so any two kill commands
;; in a row append regardless of which commands they were.
(define (record-kill text direction)
  (if (string=? text "")
      #f
      (begin
        (kill-store text direction)
        (set-box! *this-command* 'kill-region)
        #t)))

(define (kill-text text direction)
  (ensure-writable (current-buffer))
  (record-kill text direction))

(define (kill-delete buffer start end region direction)
  (ensure-region-writable buffer region)
  (record-kill (delete-region-in buffer start end region) direction))

(define (append-next-kill)
  (set-box! *this-command* 'kill-region)
  (message "If the next command is a kill, it will append"))

(define (kill-region)
  (let ((bounds (region)))
    (if bounds
        (let* ((start (car bounds))
               (end (car (cdr bounds)))
               (buffer (current-buffer))
               (shared (point-region buffer))
               (direction (if (< (point) (mark)) 'backward 'forward)))
          (cond
            ((not (equal? shared (%buffer-mark-region buffer)))
             (error "Region crosses virtual content"))
            ((= start end)
             (ensure-region-writable buffer shared)
             (message "Nothing to kill")
             (%clear-buffer-mark! buffer))
            (else
             (kill-delete buffer start end shared direction)
             (%clear-buffer-mark! buffer)
             (message "Killed region"))))
        (message "No mark set"))))

(define (copy-region)
  (let ((bounds (region)))
    (if bounds
        (let* ((start (car bounds))
               (end (car (cdr bounds)))
               (buffer (current-buffer))
               (shared (point-region buffer)))
          (cond
            ((= start end) (message "Nothing to copy"))
            ((not (equal? shared (%buffer-mark-region buffer)))
             (error "Region crosses virtual content"))
            (else
             ;; M-w appends when the previous command was a kill, but it does
             ;; not extend the chain itself (Emacs copy-region-as-kill).
             (kill-store (region-substring buffer start end shared)
                         (if (< (point) (mark)) 'backward 'forward))
             (message "Saved region"))))
        (message "No mark set"))))

(define *yank-session* (box #f))

(define (yank)
  (cond
    ((null? (kill-ring)) (error "Kill ring is empty"))
    (else
     (let* ((buffer (current-buffer))
            (start (point))
            (region (point-region buffer))
            (text (kill-ring-ref 0)))
       (ensure-region-writable buffer region)
       (insert-region buffer start text region)
       (%set-buffer-mark! buffer start)
       (set-box! *yank-session*
                 (vector buffer start (point) 0 text (kill-ring-version) region))))))

(define (yank-session-current? session)
  (and session
       (= (vector-ref session 0) (current-buffer))
       (= (vector-ref session 2) (point))
       (= (vector-ref session 5) (kill-ring-version))
       (string=? (vector-ref session 4)
                 (region-substring (vector-ref session 0)
                                   (vector-ref session 1)
                                   (vector-ref session 2)
                                   (vector-ref session 6)))))

(define (yank-pop)
  (let ((session (unbox *yank-session*))
        (ring (kill-ring))
        (previous (last-command)))
    (cond
      ((and (not (eq? previous 'yank)) (not (eq? previous 'yank-pop)))
       (error "Previous command was not a yank"))
      ((not (yank-session-current? session))
       (error "Previous command was not a yank"))
      ((<= (length ring) 1)
       (message "Kill ring has only one entry"))
      (else
       (let* ((buffer (current-buffer))
              (start (vector-ref session 1))
              (end (vector-ref session 2))
              (next (+ (vector-ref session 3) 1))
              (index (if (>= next (length ring)) 0 next))
              (text (kill-ring-ref index))
              (region (vector-ref session 6)))
         (ensure-region-writable buffer region)
         (delete-region-in buffer start end region)
         (%set-point-region! buffer start region)
         (insert-region buffer start text region)
         (%set-buffer-mark! buffer start)
         (set-box! *yank-session*
                   (vector buffer start (point) index text
                           (kill-ring-version) region)))))))

(define (blank-text? text)
  (let loop ((index 0))
    (or (>= index (string-length text))
        (let ((ch (string-ref text index)))
          (and (or (char=? ch #\space) (char=? ch #\tab))
               (loop (+ index 1)))))))

(define (kill-line)
  (let* ((buffer (current-buffer))
         (region (point-region buffer))
         (start (point))
         (bounds (region-line-bounds buffer start region))
         (end (car (cdr bounds)))
         (max (%region-end buffer region))
         (tail (region-substring buffer start end region)))
    (cond
      ((= start max)
       (message "End of buffer"))
      ((and (< start end) (not (blank-text? tail)))
       (kill-delete buffer start end region 'forward))
      ((< end max)
       (let* ((line-end (if (< (+ end 1) max) (+ end 1) max))
              (next (region-substring buffer end line-end region)))
         (if (string=? next "")
             (message "End of line")
             (kill-delete buffer start line-end region 'forward))))
      (else
       (kill-delete buffer start end region 'forward)))))

(define (kill-word)
  (let* ((buffer (current-buffer))
         (region (point-region buffer))
         (start (point)))
    (forward-word)
    (let ((end (point)))
      (set-point-region! buffer start region)
      (if (= start end)
          (message "End of buffer")
          (kill-delete buffer start end region 'forward)))))

(define (backward-kill-word)
  (let* ((buffer (current-buffer))
         (region (point-region buffer))
         (start (point)))
    (backward-word)
    (let ((end (point)))
      (set-point-region! buffer start region)
      (if (= start end)
          (message "Beginning of buffer")
          (kill-delete buffer end start region 'backward)))))

(define (open-line)
  (insert "\n"))

;; --- files / buffers ------------------------------------------------------

(define (find-file path)
  (if (file-directory? (expand-file-name path))
      (dish-open path)
      (begin
        (visit-file path)
        (set-auto-mode)
        (message (string-append "Opened " (buffer-name (current-buffer)))))))

(define (find-file-interactive)
  (let ((path (completing-read-provider "Find file: " ""
                                        (file-path-completion-provider))))
    (if (string=? path "")
        (message "Cancelled")
        (find-file path))))

(define (write-file path)
  (save-buffer-to-file path)
  ;; Saving a new buffer as `foo.scm` should switch it to scm-mode,
  ;; but never override a mode the user already chose.
  (if (eq? (major-mode) 'fundamental-mode)
      (set-auto-mode)
      #f))

(define (write-file-interactive)
  (let ((path (completing-read-provider "Write file: " ""
                                        (file-path-completion-provider))))
    (if (string=? path "")
        (message "Cancelled")
        (write-file path))))

(define (save-buffer-interactive)
  (let ((result
         (with-handler
           (lambda (error)
             (if (stale-file-error? error)
                 'stale
                 (begin (error-message (value->string error)) 'error)))
           (save-current-buffer))))
    (cond
      ((eq? result 'stale)
       (if (string-prefix?
            "y"
            (read-from-minibuffer
             "File changed on disk; save anyway? (y/n) " ""))
           (begin (save-current-buffer #t) #t)
           (begin (message "save cancelled") #f)))
      ((eq? result 'error) #f)
      (result #t)
      (else (write-file-interactive)))))

(define (insert-file path)
  (insert-file-contents path))

(define (insert-file-interactive)
  (let ((path (completing-read-provider "Insert file: " ""
                                        (file-path-completion-provider))))
    (if (string=? path "")
        (message "Cancelled")
        (insert-file path))))

(define (switch-to-buffer name)
  (let* ((existing (find-buffer name))
         (buffer (or existing (get-buffer-create name))))
    (set-buffer buffer)
    (if (not existing)
        (maybe-set-auto-mode-for-name))
    (message (string-append "Switched to " (buffer-name buffer)))))

(define (switch-to-buffer-interactive)
  (let ((name (completing-read "Switch to buffer: " "" (buffer-names))))
    (if (string=? name "")
        (message "Cancelled")
        (switch-to-buffer name))))

(define (kill-buffer-force name)
  (let ((buffer (find-buffer name)))
    (if buffer
        (begin
          (kill-buffer-object buffer)
          (message (string-append "Killed " name))
          #t)
        (begin
          (message (string-append "No buffer: " name))
          #f))))

(define (kill-buffer name)
  (let ((buffer (find-buffer name)))
    (cond
      ((not buffer) (message (string-append "No buffer: " name)) #f)
      ((buffer-modified? buffer)
       (message (string-append "Buffer " name " modified; kill anyway?"))
       #f)
      (else (kill-buffer-force name)))))

(define (kill-buffer-interactive)
  (let ((name (completing-read "Kill buffer: " "" (buffer-names))))
    (if (string=? name "")
        (message "Cancelled")
        (let ((buffer (find-buffer name)))
          (cond
            ((not buffer) (kill-buffer name))
            ((buffer-modified? buffer)
             (if (string-prefix?
                  "y"
                  (read-from-minibuffer
                   (string-append "Buffer " name " modified; kill anyway? (y/n) ")
                   ""))
                 (kill-buffer-force name)
                 (message (string-append "Buffer " name " not killed"))))
            (else (kill-buffer name)))))))

(define (modified-buffers)
  (filter (lambda (buffer) (buffer-modified? buffer)) (buffer-list)))

(define (stale-result? result)
  (and (pair? result) (eq? (car result) 'stale)))

;; Writes the visiting file. Returns the byte count, or (stale BUFFER) when the
;; file changed on disk and FORCE is false.
(define (save-file-buffer buffer force)
  (if force
      (%buffer-save-force! buffer)
      (let ((result
             (with-handler
               (lambda (error)
                 (if (stale-file-error? error)
                     (list 'stale buffer)
                     ;; The handler must not re-raise: Steel's original
                     ;; with-handler panics when it does. The error is raised
                     ;; once the handler has returned.
                     (list 'save-error (value->string error))))
               (%buffer-save! buffer))))
        (if (and (pair? result) (eq? (car result) 'save-error))
            (error (car (cdr result)))
            result))))

;; `path` is only used for buffers without a file. An empty path cancels the
;; save; the caller decides what that means. Optional FORCE overwrites a file
;; that changed on disk.
(define (save-buffer-object buffer path . options)
  (let ((force (if (null? options) #f (car options))))
    (if (buffer-file-name buffer)
        (let ((result (save-file-buffer buffer force)))
          (if (stale-result? result)
              result
              (begin
                (message (string-append "Wrote " (buffer-file-name buffer)))
                #t)))
        (if (string=? path "")
            #f
            (begin
              (%buffer-save-as! buffer (expand-file-name path))
              (message (string-append "Wrote " path))
              #t)))))

;; Returns 'saved, 'failed, (needs-path BUFFER), or (stale BUFFER).
(define (save-modified-buffers paths)
  (let loop ((buffers (modified-buffers)) (paths paths))
    (cond
      ((null? buffers) 'saved)
      ((buffer-file-name (car buffers))
       (let ((result (save-buffer-object (car buffers) "")))
         (cond
           ((stale-result? result) result)
           (result (loop (cdr buffers) paths))
           (else 'failed))))
      ((null? paths) (list 'needs-path (car buffers)))
      (else
        (let ((result (save-buffer-object (car buffers) (car paths))))
          (cond
            ((stale-result? result) result)
            (result (loop (cdr buffers) (cdr paths)))
            (else 'failed)))))))

(define (affirmative-answer? answer)
  (string-prefix? "y" (string-downcase answer)))

;; Returns 'quit, 'canceled, (needs-path BUFFER), or (stale BUFFER) for the
;; caller to resolve. A stale file is never overwritten without confirmation.
(define (save-buffers-and-quit answer paths)
  (if (null? (modified-buffers))
      (begin (zako-quit) 'quit)
      (if (affirmative-answer? answer)
          (let* ((error-text (box #f))
                 (result
                  (with-handler
                    (lambda (error)
                      (set-box! error-text (value->string error))
                      'failed)
                    (save-modified-buffers paths))))
            (cond
              ((eq? result 'saved) (zako-quit) 'quit)
              ((stale-result? result) result)
              ((and (pair? result) (eq? (car result) 'needs-path)) result)
              (else
               (message (if (unbox error-text)
                            (string-append "Quit canceled: " (unbox error-text))
                            "Quit canceled"))
               'canceled)))
          (begin (zako-quit) 'quit))))

(define (quit-answer-action answer)
  (let ((answer (string-downcase answer)))
    (cond
      ((string-prefix? "y" answer) 'save)
      ((string-prefix? "n" answer) 'discard)
      (else 'cancel))))

(define (discard-buffers-prompt)
  (let* ((names (map buffer-name (modified-buffers)))
         (count (length names)))
    (string-append "Discard "
                   (number->string count)
                   (if (= count 1) " unsaved buffer (" " unsaved buffers (")
                   (string-join names ", ")
                   ")? (y/n) ")))

(define (save-buffers-and-quit-interactive)
  (if (null? (modified-buffers))
      (save-buffers-and-quit "n" '())
      (let* ((answer (read-from-minibuffer "Save modified buffers? (y/n) " ""))
             (action (quit-answer-action answer)))
        (cond
          ((eq? action 'save)
           (let loop ((paths '()))
             (let ((result (save-buffers-and-quit answer paths)))
               (cond
                 ((and (pair? result) (eq? (car result) 'needs-path))
                  (let* ((buffer (car (cdr result)))
                         (path (read-from-minibuffer
                                (string-append "Save buffer "
                                               (buffer-name buffer)
                                               " to file: ")
                                "")))
                    (loop (append paths (list path)))))
                 ((stale-result? result)
                  (if (affirmative-answer?
                       (read-from-minibuffer
                        "File changed on disk; save anyway? (y/n) " ""))
                      (begin
                        (save-buffer-object (car (cdr result)) "" #t)
                        (loop paths))
                      (begin (message "save cancelled") 'canceled)))
                 (else result)))))
          ((eq? action 'discard)
           (if (affirmative-answer?
                (read-from-minibuffer (discard-buffers-prompt) ""))
               (save-buffers-and-quit "n" '())
               (begin (message "Quit canceled") 'canceled)))
          (else
           (message "Quit canceled")
           'canceled)))))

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

(define (source-line-at-display position)
  (let* ((buffer (current-buffer))
         (source-position (source-pos buffer position)))
    (if (number? source-position)
        (let ((source (source-text buffer)))
          (let loop ((index 0) (line 1))
            (if (or (>= index source-position)
                    (>= index (string-length source)))
                line
                (loop (+ index 1)
                      (if (char=? (string-ref source index) #\newline)
                          (+ line 1)
                          line)))))
        (line-number-at-pos position))))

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
                              (number->string (source-line-at-display start))
                              ": "
                              (value->string error)))
              #f)
            (let ((value (eval-string text)))
              (message (string-append "=> " (value->string value)))
              (list value))))
        (let ((state (with-handler (lambda (error) #f)
                                   (%parse-partial-sexp buffer position))))
          (if (and state (vector-ref state 8))
              (error-message
               (string-append "Eval error at line "
                              (number->string
                               (source-line-at-display position))
                              ": Unexpected EOF"))
              (message "No sexp before point"))))))

(define (execute-extended-command name)
  (let ((symbol (string->symbol name)))
    (if (command-lookup symbol)
        (run-command symbol)
        (message (string-append "No command: " name)))))

(define (command-first-binding symbol)
  (let ((entry (find-first (lambda (entry) (eq? (cdr entry) symbol))
                           (keymap-entries global-map))))
    (if entry (car entry) "")))

(define (command-completion-item name)
  (let* ((symbol (string->symbol name))
         (doc (command-doc symbol)))
    (completion-item name name (command-first-binding symbol)
                     (if doc doc ""))))

(define (command-completion-provider input)
  (map command-completion-item (command-names)))

(define (execute-extended-command-interactive)
  (let ((name (completing-read-provider "M-x " "" command-completion-provider)))
    (if (string=? name "")
        (message "Quit")
        (execute-extended-command name))))

(define (load-file path)
  (load-scheme-file path))

(define (load-file-interactive)
  (let* ((current (buffer-file-name (current-buffer)))
         (path (completing-read-provider "Load file: "
                                         (if current current "")
                                         (file-path-completion-provider))))
    (if (string=? path "")
        (message "Cancelled")
        (load-file path))))

(define (keyboard-quit)
  (set-key-prefix! '())
  (clear-mark-if-set)
  (message "Quit"))

(define (view-messages)
  (let ((buffer (get-buffer-create "*messages*")))
    (set-buffer buffer)
    (delete-region 0 (point-max))
    (insert (string-join (reverse (messages-list)) "\n"))
    (set-buffer-modified! buffer #f)
    (set-buffer-edit-mode! buffer (quote locked))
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
(define save-buffer save-buffer-interactive)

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
(register-command! 'forward-char-cross-region
                   "Move into or across the next region." forward-char-cross-region)
(register-command! 'backward-char-cross-region
                   "Move into or across the previous region." backward-char-cross-region)
(register-command! 'next-line-cross-region
                   "Move to the next line across regions." next-line-cross-region)
(register-command! 'previous-line-cross-region
                   "Move to the previous line across regions." previous-line-cross-region)
(register-command! 'forward-word-cross-region
                   "Move a word across regions." forward-word-cross-region)
(register-command! 'backward-word-cross-region
                   "Move a word back across regions." backward-word-cross-region)
(register-command! 'toggle-point-region
                   "Switch the cursor to the region on the other side of a boundary."
                   toggle-point-region)
(register-command! 'move-beginning-of-buffer "Move to buffer start." beginning-of-buffer)
(register-command! 'move-end-of-buffer "Move to buffer end." end-of-buffer)
(register-command! 'scroll-up "Scroll forward a screenful." scroll-up)
(register-command! 'scroll-down "Scroll backward a screenful." scroll-down)
(register-command! 'recenter "Centre point in the window." recenter-top-bottom)
(register-command! 'self-insert "Insert a character, honoring electric-pair-mode." self-insert)
(register-command! 'delete-char "Delete the grapheme at point." delete-char)
(register-command! 'delete-backward-char "Delete the grapheme before point." delete-backward-char)
(register-command! 'newline "Insert a newline." newline)
(register-command! 'newline-and-indent "Insert a newline and indent." newline-and-indent)
(register-command! 'indent-for-tab-command "Indent the current line." indent-for-tab-command)
(register-command! 'set-mark-command "Set the mark at point." set-mark-command)
(register-command! 'append-next-kill
                   "Make the next kill append to the previous one."
                   append-next-kill)
(register-command! 'kill-region "Kill the active region." kill-region)
(register-command! 'copy-region "Copy the active region." copy-region)
(register-command! 'yank "Insert the last killed text." yank)
(register-command! 'yank-pop "Replace the last yank with an older kill." yank-pop)
(register-command! 'kill-line "Kill to end of line." kill-line)
(register-command! 'kill-word "Kill to the end of the next word." kill-word)
(register-command! 'backward-kill-word
                   "Kill back to the start of the previous word."
                   backward-kill-word)
(register-command! 'open-line "Insert a newline at point." open-line)
(register-command! 'undo "Undo the last change." undo)
(register-command! 'redo "Redo the last undone change." redo)
(register-command! 'find-file "Visit a file." find-file-interactive)
(register-command! 'save-buffer "Save the current buffer." save-buffer-interactive)
(register-command! 'write-file "Write the current buffer to a new file." write-file-interactive)
(register-command! 'insert-file "Insert a file at point." insert-file-interactive)
(register-command! 'switch-to-buffer "Switch to another buffer." switch-to-buffer-interactive)
(register-command! 'kill-buffer "Kill a buffer." kill-buffer-interactive)
(register-command! 'save-buffers-and-quit "Save modified buffers, then exit; discarding needs confirmation." save-buffers-and-quit-interactive)
(register-command! 'split-window-below "Split the selected window above/below." split-window-below)
(register-command! 'split-window-right "Split the selected window side by side." split-window-right)
(register-command! 'other-window "Select the next window." other-window)
(register-command! 'delete-window "Delete the selected window." delete-window)
(register-command! 'delete-other-windows "Delete all other windows." delete-other-windows)
(register-command! 'eval-last-sexp "Evaluate the sexp before point." eval-last-sexp)
(register-command! 'execute-extended-command "Read a command name and run it." execute-extended-command-interactive)
(register-command! 'load-file "Load a Scheme file." load-file-interactive)
(register-command! 'keyboard-quit "Cancel the current prefix or command." keyboard-quit)
(register-command! 'view-messages "Show the *messages* log." view-messages)

(provide
  append-next-kill backward-char backward-char-cross-region backward-kill-word
  backward-word backward-word-cross-region
  beginning-of-buffer beginning-of-line
  copy-region delete-backward-char delete-char
  delete-other-windows discard-buffers-prompt ensure-writable eval-last-sexp
  execute-extended-command find-file
  backward-node describe-node forward-char forward-char-cross-region
  forward-node forward-word forward-word-cross-region
  handle-event handle-key indent-for-tab-command mark-node up-node
  insert-file keyboard-quit kill-buffer kill-buffer-force kill-delete kill-line
  kill-region kill-store kill-text kill-word last-command load-file
  move-beginning-of-buffer move-beginning-of-line move-end-of-buffer
  move-end-of-line newline newline-and-indent next-line
  next-line-cross-region previous-line previous-line-cross-region
  quit-answer-action recenter-top-bottom record-command! this-command
  toggle-point-region
  view-messages
  run-command running? save-buffer save-buffer-object save-buffers-and-quit
  scroll-down
  scroll-up self-insert set-mark-command set-running!
  end-of-buffer end-of-line
  switch-to-buffer write-file yank yank-pop)
