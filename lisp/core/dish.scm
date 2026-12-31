;;; dish.scm --- a dired-like directory editor.

(require "util.scm")
(require "vars.scm")
(require "messages.scm")
(require "hooks.scm")
(require "keymap.scm")
(require "buffer.scm")
(require "files.scm")
(require "modes.scm")
(require "minibuffer.scm")
(require "completion.scm")
(require "kill-ring.scm")

(define-buffer-local dish-directory #f)
(define-buffer-local dish-entries '())
(define-buffer-local dish-marks '())
(define-buffer-local dish-sort 'name)
(define-buffer-local dish-return #f)

(define dish-header-lines 3)

(define (dish-buffer?)
  (eq? (major-mode) 'dish-mode))

(define (dish-trailing-separator? path)
  (or (string-suffix? "/" path)
      (string-suffix? "\\" path)))

(define (dish-normalize-directory path)
  (let loop ((current (normalize-path path)))
    (if (and (> (string-length current) 1)
             (dish-trailing-separator? current)
             (not (string=? (dirname current) "")))
        (loop (substring current 0 (- (string-length current) 1)))
        current)))

(define (dish-display-directory directory)
  (if (dish-trailing-separator? directory)
      directory
      (string-append directory (path-completion-separator directory))))

(define (dish-pad-left text width)
  (let ((missing (- width (string-length text))))
    (if (> missing 0)
        (string-append (replicate " " missing) text)
        text)))

(define (dish-pad-right text width)
  (let ((missing (- width (string-length text))))
    (if (> missing 0)
        (string-append text (replicate " " missing))
        text)))

;; --- entries -------------------------------------------------------------

(define (dish-entry-name entry) (vector-ref entry 0))
(define (dish-entry-directory? entry) (vector-ref entry 1))
(define (dish-entry-symlink? entry) (vector-ref entry 2))
(define (dish-entry-size entry) (vector-ref entry 3))
(define (dish-entry-mtime entry) (vector-ref entry 4))
(define (dish-entry-mode entry) (vector-ref entry 5))

(define (dish-strip-entry-slash name)
  (if (string-suffix? "/" name)
      (substring name 0 (- (string-length name) 1))
      name))

(define (dish-entry-from-raw directory raw)
  (let* ((name (dish-strip-entry-slash raw))
         (stat (file-stat (path-join directory name))))
    (if (= (vector-length stat) 0)
        #f
        (vector name
                (vector-ref stat 0)
                (vector-ref stat 1)
                (vector-ref stat 2)
                (vector-ref stat 3)
                (vector-ref stat 4)))))

(define (dish-sort-entries entries key)
  (sort entries
        (lambda (a b)
          (let ((name-a (dish-entry-name a))
                (name-b (dish-entry-name b)))
            (cond
              ((string=? name-a name-b) #f)
              ((eq? key 'size)
               (let ((size-a (dish-entry-size a))
                     (size-b (dish-entry-size b)))
                 (if (= size-a size-b)
                     (string<? name-a name-b)
                     (< size-a size-b))))
              ((eq? key 'time)
               (let ((time-a (dish-entry-mtime a))
                     (time-b (dish-entry-mtime b)))
                 (if (string=? time-a time-b)
                     (string<? name-a name-b)
                     (string<? time-a time-b))))
              (else (string<? name-a name-b)))))))

(define (dish-read-entries directory key)
  (dish-sort-entries
    (filter (lambda (entry) entry)
            (map (lambda (raw) (dish-entry-from-raw directory raw))
                 (directory-files directory)))
    key))

(define (dish-entry-path name-or-entry)
  (let ((name (if (string? name-or-entry)
                  name-or-entry
                  (dish-entry-name name-or-entry))))
    (path-join (dish-directory) name)))

(define (dish-entry-display-name entry)
  (let ((name (dish-entry-name entry)))
    (cond
      ((dish-entry-symlink? entry) (string-append name "@"))
      ((dish-entry-directory? entry) (string-append name "/"))
      (else name))))

;; --- marks ---------------------------------------------------------------

(define (dish-mark-of name)
  (let ((entry (assoc name (dish-marks))))
    (if entry (cdr entry) "")))

(define (dish-marked? name)
  (not (string=? (dish-mark-of name) "")))

(define (dish-flagged? name)
  (string=? (dish-mark-of name) "D"))

(define (dish-set-mark! name marker)
  (let ((marks (alist-remove name (dish-marks))))
    (setq-local dish-marks
                (if (string=? marker "")
                    marks
                    (cons (cons name marker) marks)))))

(define (dish-marked-entries)
  (filter (lambda (entry) (dish-marked? (dish-entry-name entry)))
          (dish-entries)))

(define (dish-flagged-entries)
  (filter (lambda (entry) (dish-flagged? (dish-entry-name entry)))
          (dish-entries)))

;; --- rendering -----------------------------------------------------------

(define (dish-format-entry entry)
  (let* ((name (dish-entry-name entry))
         (marker (dish-mark-of name))
         (mark (if (string=? marker "") " " marker))
         (size (if (dish-entry-directory? entry)
                   "-"
                   (number->string (dish-entry-size entry))))
         (mode (dish-entry-mode entry)))
    (string-append mark " "
                   (if (string=? mode "") "----------" mode) " "
                   (dish-pad-left size 8) "  "
                   (dish-pad-right (dish-entry-mtime entry) 16) "  "
                   (dish-entry-display-name entry))))

(define (dish-format-text)
  (let* ((directory (dish-directory))
         (entries (dish-entries))
         (marks (dish-marks))
         (header (string-append "  " (dish-display-directory directory)))
         (summary (string-append
                    "  " (number->string (length entries))
                    " entries  |  Sort: " (symbol->string (dish-sort))
                    "  |  Marks: " (number->string (length marks))))
         (body (if (null? entries)
                   "  (empty)"
                   (string-join (map dish-format-entry entries) "\n"))))
    (string-append header "\n" summary "\n\n" body "\n")))

(define (dish-add-line-overlay line face)
  (let* ((bounds (line-bounds line))
         (start (car bounds))
         (end (car (cdr bounds))))
    (if (< start end)
        (%overlay-add (current-buffer) start end face)
        #f)))

(define (dish-apply-overlays)
  (let ((buffer (current-buffer)))
    (dish-add-line-overlay 0 "dish-header")
    (dish-add-line-overlay 1 "dish-header")
    (let loop ((entries (dish-entries)) (line dish-header-lines))
      (if (null? entries)
          #t
          (let* ((entry (car entries))
                 (bounds (line-bounds line))
                 (start (car bounds))
                 (end (car (cdr bounds)))
                 (marked? (dish-marked? (dish-entry-name entry))))
            (cond
              (marked?
               (if (< start end)
                   (%overlay-add buffer start end "dish-marked")
                   #f))
              ((dish-entry-directory? entry)
               (let ((name-length (string-length (dish-entry-display-name entry))))
                 (if (and (< start end) (>= (- end start) name-length))
                     (%overlay-add buffer (- end name-length) end "dish-directory")
                     #f)))
              (else #f))
            (loop (cdr entries) (+ line 1)))))))

(define (dish-goto-line-col line col)
  (let* ((max-line (char-line (point-max)))
         (target-line (if (< line 0) 0 (if (> line max-line) max-line line)))
         (bounds (line-bounds target-line))
         (start (car bounds))
         (end (car (cdr bounds)))
         (max-col (- end start))
         (target-col (if (< col 0) 0 (if (> col max-col) max-col col))))
    (goto-char (+ start target-col))))

(define (dish-install-text! text)
  (let* ((buffer (current-buffer))
         (line (current-line-index))
         (col (- (point) (beginning-of-line-position))))
    (set-buffer-edit-mode! buffer 'writable)
    (set-buffer-text! buffer text)
    (set-buffer-edit-mode! buffer 'read-only)
    (set-buffer-modified! buffer #f)
    (dish-apply-overlays)
    (dish-goto-line-col line col)))

(define (dish-rerender)
  (dish-install-text! (dish-format-text)))

(define (dish-entry-index name entries)
  (let loop ((rest entries) (index 0))
    (cond
      ((null? rest) #f)
      ((string=? (dish-entry-name (car rest)) name) index)
      (else (loop (cdr rest) (+ index 1))))))

(define (dish-entry-index-at-line line)
  (let ((index (- line dish-header-lines)))
    (if (and (>= index 0) (< index (length (dish-entries))))
        index
        #f)))

(define (dish-entry-at-line line)
  (let ((index (dish-entry-index-at-line line)))
    (if index (list-ref (dish-entries) index) #f)))

(define (dish-current-entry)
  (dish-entry-at-line (current-line-index)))

(define (dish-goto-entry-index index)
  (if index
      (dish-goto-line-col (+ dish-header-lines index) 0)
      #f))

(define (dish-goto-entry-name name)
  (dish-goto-entry-index (dish-entry-index name (dish-entries))))

(define (dish-reload)
  (let* ((directory (dish-directory))
         (old-line (current-line-index))
         (old-entry (dish-entry-at-line old-line))
         (old-name (if old-entry (dish-entry-name old-entry) #f))
         (entries (dish-read-entries directory (dish-sort)))
         (pruned-marks
          (filter (lambda (mark)
                    (any (lambda (entry)
                           (string=? (dish-entry-name entry) (car mark)))
                         entries))
                  (dish-marks))))
    (setq-local dish-entries entries)
    (setq-local dish-marks pruned-marks)
    (dish-install-text! (dish-format-text))
    (let ((target-index (if old-name (dish-entry-index old-name entries) #f)))
      (cond
        (target-index (dish-goto-entry-index target-index))
        ((null? entries) (dish-goto-line-col 0 0))
        (else
         (let* ((last-index (- (length entries) 1))
                (line-index (max 0 (min last-index (- old-line dish-header-lines)))))
           (dish-goto-entry-index line-index)))))
    entries))

;; --- opening and navigation ---------------------------------------------

(define (dish-open path)
  (let ((directory (dish-normalize-directory path)))
    (if (not (file-directory? directory))
        (error (string-append "Not a directory: " directory))
        (let* ((existing (find-buffer directory))
               (buffer (or existing (get-buffer-create directory)))
               (previous (current-buffer))
               (previous-point (point)))
          (set-buffer buffer)
          (if (not (eq? previous buffer))
              (setq-local dish-return (cons previous previous-point))
              #f)
          (if (not existing)
              (begin
                (setq-local dish-marks '())
                (setq-local dish-sort 'name)
                (setq-local dish-directory directory)
                (dish-mode)
                (dish-reload))
              (begin
                (setq-local dish-directory directory)
                (dish-mode)
                (dish-reload)))
          (message (string-append "Dish: " directory))
          buffer))))

(define (dish-read-directory initial)
  (completing-read-provider
    "Dish directory: "
    (dish-display-directory (dish-normalize-directory initial))
    (file-path-completion-provider)))

(define (dish-interactive)
  (let ((path (dish-read-directory (default-directory))))
    (if (string=? path "")
        (message "Cancelled")
        (dish-open path))))

(define (dish-open-entry)
  (let ((entry (dish-current-entry)))
    (if (not entry)
        (begin (message "No file on this line") #f)
        (let ((path (dish-entry-path entry)))
          (if (dish-entry-directory? entry)
              (dish-open path)
              (begin
                (visit-file path)
                (set-auto-mode)
                (message (string-append "Opened " (buffer-name (current-buffer))))
                (current-buffer)))))))

(define (dish-up-directory)
  (let ((directory (dish-directory)))
    (if (not directory)
        (begin (message "Not a dish buffer") #f)
        (let ((parent (dirname directory)))
          (if (or (string=? parent "") (string=? parent directory))
              (begin (message "At root directory") #f)
              (dish-open parent))))))

(define (dish-refresh)
  (if (not (dish-buffer?))
      (error "Not a dish buffer")
      (begin
        (dish-reload)
        (message (string-append "Refreshed " (dish-directory)))
        #t)))

(define (dish-quit)
  (let ((return (dish-return))
        (current (current-buffer)))
    (cond
      ((and return
            (member (car return) (buffer-list))
            (not (eq? (car return) current)))
       (set-buffer (car return))
       (goto-char (cdr return)))
      (else
       (let ((scratch (or (find-buffer "*scratch*")
                          (get-buffer-create "*scratch*"))))
         (if (eq? scratch current)
             #f
             (set-buffer scratch)))))
    (if (member current (buffer-list))
        (kill-buffer-object current)
        #f)
    (message "Quit")))

;; --- marking and file operations ----------------------------------------

(define (dish-entry-line-after line)
  (let ((count (length (dish-entries))))
    (if (<= count 0)
        line
        (min (+ line 1) (+ dish-header-lines (- count 1))))))

(define (dish-mark-current! marker)
  (let* ((line (current-line-index))
         (entry (dish-entry-at-line line)))
    (if (not entry)
        (begin (message "No file on this line") #f)
        (begin
          (dish-set-mark! (dish-entry-name entry) marker)
          (dish-rerender)
          (dish-goto-line-col (dish-entry-line-after line) 0)
          #t))))

(define (dish-mark)
  (dish-mark-current! "*"))

(define (dish-unmark)
  (dish-mark-current! ""))

(define (dish-flag-delete)
  (dish-mark-current! "D"))

(define (dish-unmark-backward)
  (let* ((target (- (current-line-index) 1))
         (entry (if (>= target dish-header-lines)
                    (dish-entry-at-line target)
                    #f)))
    (if (not entry)
        (begin (message "No previous file") #f)
        (begin
          (dish-set-mark! (dish-entry-name entry) "")
          (dish-rerender)
          (dish-goto-line-col target 0)
          #t))))

(define (dish-unmark-all)
  (setq-local dish-marks '())
  (dish-rerender)
  (message "Unmarked all")
  #t)

(define (dish-toggle-marks)
  (setq-local dish-marks
              (map (lambda (entry) (cons (dish-entry-name entry) "*"))
                   (filter (lambda (entry)
                             (not (dish-marked? (dish-entry-name entry))))
                           (dish-entries))))
  (dish-rerender)
  #t)

(define (dish-affirmative? answer)
  (string-prefix? "y" (string-downcase answer)))

(define (dish-path-exists? path)
  (with-handler (lambda (error) #f)
    (> (vector-length (file-stat path)) 0)))

(define (dish-delete-entry-names names recursive)
  (if (null? names)
      (begin (message "No files marked") 0)
      (let ((directory (dish-directory))
            (failure (box #f))
            (deleted (box '())))
        (with-handler
          (lambda (error)
            (set-box! failure (value->string error)))
          (for-each
            (lambda (name)
              (delete-path (path-join directory name) recursive)
              (set-box! deleted (cons name (unbox deleted))))
            names))
        (let ((deleted-names (unbox deleted)))
          (setq-local dish-marks
                      (filter (lambda (mark)
                                (not (member (car mark) deleted-names)))
                              (dish-marks))))
        (dish-reload)
        (if (unbox failure)
            (error (string-append "Dish: " (unbox failure)))
            (let ((count (length (unbox deleted))))
              (message (string-append "Deleted " (number->string count) " entries"))
              count)))))

(define (dish-delete-flagged recursive)
  (dish-delete-entry-names
    (map dish-entry-name (dish-flagged-entries))
    recursive))

(define (dish-delete-marked recursive)
  (dish-delete-entry-names
    (map dish-entry-name (dish-marked-entries))
    recursive))

(define (dish-delete-entry name recursive)
  (dish-delete-entry-names (list name) recursive))

(define (dish-delete-flagged-interactive)
  (let ((entries (dish-flagged-entries)))
    (if (null? entries)
        (begin (message "No files flagged for deletion") #f)
        (let* ((has-directory
                (any (lambda (entry) (dish-entry-directory? entry)) entries))
               (prompt (string-append
                         "Delete " (number->string (length entries))
                         " flagged entr" (if (= (length entries) 1) "y" "ies")
                         (if has-directory " (directories recursively)" "")
                         "? (y or n) "))
               (answer (read-from-minibuffer prompt "")))
          (if (dish-affirmative? answer)
              (dish-delete-flagged #t)
              (message "Delete cancelled"))))))

(define (dish-delete-current-interactive)
  (let ((marked (dish-marked-entries))
        (entry (dish-current-entry)))
    (cond
      ((not (null? marked))
       (let* ((has-directory
               (any (lambda (item) (dish-entry-directory? item)) marked))
              (prompt (string-append
                        "Delete " (number->string (length marked))
                        " marked entr" (if (= (length marked) 1) "y" "ies")
                        (if has-directory " (directories recursively)" "")
                        "? (y or n) "))
              (answer (read-from-minibuffer prompt "")))
         (if (dish-affirmative? answer)
             (dish-delete-marked #t)
             (message "Delete cancelled"))))
      ((not entry)
       (begin (message "No file on this line") #f))
      (else
       (let* ((name (dish-entry-name entry))
              (directory? (dish-entry-directory? entry))
              (prompt (if directory?
                          (string-append "Delete directory " name
                                         " recursively? (y or n) ")
                          (string-append "Delete file " name "? (y or n) ")))
              (answer (read-from-minibuffer prompt "")))
         (if (dish-affirmative? answer)
             (dish-delete-entry name #t)
             (message "Delete cancelled")))))))

(define (dish-rename-entry old-name new-name)
  (if (or (string=? old-name "") (string=? new-name ""))
      (error "Rename requires a name")
      (let* ((source (dish-entry-path old-name))
             (target (path-join (dish-directory) new-name)))
        (cond
          ((string=? source target)
           (message "No change")
           source)
          ((dish-path-exists? target)
           (error (string-append "Destination exists: " target)))
          (else
           (rename-path source target)
           (dish-reload)
           (dish-goto-entry-name (basename target))
           (message (string-append "Renamed " old-name " to " target))
           target)))))

(define (dish-copy-entry name target)
  (let* ((source (dish-entry-path name))
         (resolved (path-join (dish-directory) target))
         (destination (if (file-directory? resolved)
                          (path-join resolved (basename source))
                          resolved)))
    (cond
      ((string=? source destination)
       (error "Source and destination are the same"))
      ((dish-path-exists? destination)
       (error (string-append "Destination exists: " destination)))
      (else
       (copy-path source destination)
       (dish-reload)
       (dish-goto-entry-name (basename destination))
       (message (string-append "Copied " name " to " destination))
       destination))))

(define (dish-copy-names names target-directory)
  (if (null? names)
      (begin (message "No files marked") 0)
      (let* ((directory (dish-directory))
             (target (path-join directory target-directory)))
        (if (not (file-directory? target))
            (error (string-append "Not a directory: " target))
            (let ((failure (box #f))
                  (copied (box '())))
              (with-handler
                (lambda (error)
                  (set-box! failure (value->string error)))
                (for-each
                  (lambda (name)
                    (let* ((source (path-join directory name))
                           (destination (path-join target (basename source))))
                      (if (dish-path-exists? destination)
                          (error (string-append "Destination exists: " destination))
                          (begin
                            (copy-path source destination)
                            (set-box! copied (cons destination (unbox copied)))))))
                  names))
              (dish-reload)
              (if (unbox failure)
                  (error (string-append "Dish: " (unbox failure)))
                  (let ((count (length (unbox copied))))
                    (message (string-append
                               "Copied " (number->string count) " entries"))
                    count)))))))

(define (dish-copy-marked target-directory)
  (dish-copy-names (map dish-entry-name (dish-marked-entries))
                   target-directory))

(define (dish-rename-names names target-directory)
  (if (null? names)
      (begin (message "No files marked") 0)
      (let* ((directory (dish-directory))
             (target (path-join directory target-directory)))
        (if (not (file-directory? target))
            (error (string-append "Not a directory: " target))
            (let ((failure (box #f))
                  (renamed (box '())))
              (with-handler
                (lambda (error)
                  (set-box! failure (value->string error)))
                (for-each
                  (lambda (name)
                    (let* ((source (path-join directory name))
                           (destination (path-join target (basename source))))
                      (cond
                        ((string=? source destination)
                         (set-box! renamed (cons destination (unbox renamed))))
                        ((dish-path-exists? destination)
                         (error (string-append "Destination exists: " destination)))
                        (else
                         (rename-path source destination)
                         (set-box! renamed (cons destination (unbox renamed)))))))
                  names))
              (dish-reload)
              (if (unbox failure)
                  (error (string-append "Dish: " (unbox failure)))
                  (let ((count (length (unbox renamed))))
                    (message (string-append
                               "Renamed " (number->string count) " entries"))
                    count)))))))

(define (dish-rename-marked target-directory)
  (dish-rename-names (map dish-entry-name (dish-marked-entries))
                     target-directory))

(define (dish-create-directory name)
  (if (string=? name "")
      (error "Directory name is empty")
      (let ((target (path-join (dish-directory) name)))
        (if (dish-path-exists? target)
            (error (string-append "Already exists: " target))
            (begin
              (make-directory target)
              (dish-reload)
              (dish-goto-entry-name (basename target))
              (message (string-append "Created directory " target))
              target)))))

(define (dish-rename-current-interactive)
  (let ((marked (dish-marked-entries))
        (entry (dish-current-entry)))
    (cond
      ((not (null? marked))
       (let ((target (read-from-minibuffer
                       (string-append "Rename " (number->string (length marked))
                                      " marked entries to directory: ")
                       (dish-directory))))
         (if (string=? target "")
             (message "Cancelled")
             (dish-rename-marked target))))
      ((not entry)
       (begin (message "No file on this line") #f))
      (else
       (let* ((name (dish-entry-name entry))
              (new-name (read-from-minibuffer
                          (string-append "Rename " name " to: ") name)))
         (if (string=? new-name "")
             (message "Cancelled")
             (dish-rename-entry name new-name)))))))

(define (dish-copy-current-interactive)
  (let ((marked (dish-marked-entries))
        (entry (dish-current-entry)))
    (cond
      ((not (null? marked))
       (let ((target (read-from-minibuffer
                       (string-append "Copy " (number->string (length marked))
                                      " marked entries to directory: ")
                       (dish-directory))))
         (if (string=? target "")
             (message "Cancelled")
             (dish-copy-marked target))))
      ((not entry)
       (begin (message "No file on this line") #f))
      (else
       (let* ((name (dish-entry-name entry))
              (target (read-from-minibuffer
                        (string-append "Copy " name " to: ") name)))
         (if (string=? target "")
             (message "Cancelled")
             (dish-copy-entry name target)))))))

(define (dish-create-directory-interactive)
  (let ((name (read-from-minibuffer "Create directory: " "")))
    (if (string=? name "")
        (message "Cancelled")
        (dish-create-directory name))))

(define (dish-sort-cycle)
  (let* ((entry (dish-current-entry))
         (name (if entry (dish-entry-name entry) #f))
         (next (cond
                 ((eq? (dish-sort) 'name) 'time)
                 ((eq? (dish-sort) 'time) 'size)
                 (else 'name))))
    (setq-local dish-sort next)
    (setq-local dish-entries (dish-sort-entries (dish-entries) next))
    (dish-rerender)
    (if name
        (dish-goto-entry-name name)
        #f)
    (message (string-append "Sort: " (symbol->string next)))
    next))

(define (dish-copy-filename-as-kill)
  (let ((entry (dish-current-entry)))
    (if (not entry)
        (begin (message "No file on this line") #f)
        (let ((name (dish-entry-name entry)))
          (kill-new name)
          (message (string-append "Killed " name))
          name))))

;; --- mode and commands ---------------------------------------------------

(define dish-mode-map (make-keymap))
(define-key dish-mode-map (kbd "Enter") 'dish-open-entry)
(define-key dish-mode-map (kbd "f") 'dish-open-entry)
(define-key dish-mode-map (kbd "^") 'dish-up-directory)
(define-key dish-mode-map (kbd "g") 'dish-refresh)
(define-key dish-mode-map (kbd "q") 'dish-quit)
(define-key dish-mode-map (kbd "m") 'dish-mark)
(define-key dish-mode-map (kbd "u") 'dish-unmark)
(define-key dish-mode-map (kbd "d") 'dish-flag-delete)
(define-key dish-mode-map (kbd "Delete") 'dish-unmark-backward)
(define-key dish-mode-map (kbd "Backspace") 'dish-unmark-backward)
(define-key dish-mode-map (kbd "U") 'dish-unmark-all)
(define-key dish-mode-map (kbd "t") 'dish-toggle-marks)
(define-key dish-mode-map (kbd "x") 'dish-delete-flagged-interactive)
(define-key dish-mode-map (kbd "D") 'dish-delete-current-interactive)
(define-key dish-mode-map (kbd "C") 'dish-copy-current-interactive)
(define-key dish-mode-map (kbd "R") 'dish-rename-current-interactive)
(define-key dish-mode-map (kbd "+") 'dish-create-directory-interactive)
(define-key dish-mode-map (kbd "s") 'dish-sort-cycle)
(define-key dish-mode-map (kbd "w") 'dish-copy-filename-as-kill)
(define-key dish-mode-map (kbd "SPC") 'next-line)
(define-key dish-mode-map (kbd "n") 'next-line)
(define-key dish-mode-map (kbd "p") 'previous-line)
(define-key dish-mode-map (kbd "S-SPC") 'previous-line)
(define-key dish-mode-map (kbd "<") 'move-beginning-of-buffer)
(define-key dish-mode-map (kbd ">") 'move-end-of-buffer)

(define (dish-mode)
  (set-major-mode! 'dish-mode "Dish")
  (use-local-map dish-mode-map)
  (run-hooks 'after-change-major-mode-hook))

(register-command! 'dish "Edit a directory in a Dish buffer." dish-interactive)
(register-command! 'dish-open-entry "Open the file or directory on this line." dish-open-entry)
(register-command! 'dish-up-directory "Open the parent directory." dish-up-directory)
(register-command! 'dish-refresh "Re-read and redraw the directory listing." dish-refresh)
(register-command! 'dish-quit "Close the Dish buffer and return." dish-quit)
(register-command! 'dish-mark "Mark the file on this line and move down." dish-mark)
(register-command! 'dish-unmark "Unmark the file on this line and move down." dish-unmark)
(register-command! 'dish-flag-delete "Flag the file on this line for deletion." dish-flag-delete)
(register-command! 'dish-unmark-backward "Unmark the previous line and move up." dish-unmark-backward)
(register-command! 'dish-unmark-all "Remove all marks in this Dish buffer." dish-unmark-all)
(register-command! 'dish-toggle-marks "Toggle marks on all files." dish-toggle-marks)
(register-command! 'dish-delete-flagged "Delete all flagged files." dish-delete-flagged-interactive)
(register-command! 'dish-delete-current "Delete the file on this line." dish-delete-current-interactive)
(register-command! 'dish-copy-current "Copy the file on this line." dish-copy-current-interactive)
(register-command! 'dish-rename-current "Rename the file on this line." dish-rename-current-interactive)
(register-command! 'dish-create-directory "Create a directory in this listing." dish-create-directory-interactive)
(register-command! 'dish-sort-cycle "Cycle listing sort between name, time and size." dish-sort-cycle)
(register-command! 'dish-copy-filename-as-kill "Copy the file name on this line to the kill ring." dish-copy-filename-as-kill)

(provide
  dish-buffer? dish-copy-current-interactive dish-copy-entry dish-copy-marked
  dish-copy-names dish-copy-filename-as-kill dish-create-directory
  dish-create-directory-interactive dish-current-entry
  dish-delete-current-interactive dish-delete-entry dish-delete-flagged
  dish-delete-flagged-interactive dish-delete-marked dish-directory
  dish-entries dish-entry-directory? dish-entry-mode dish-entry-mtime
  dish-entry-name dish-entry-path dish-entry-size dish-entry-symlink?
  dish-flag-delete dish-interactive dish-mark dish-marked-entries dish-marks
  dish-mode dish-open dish-open-entry dish-quit dish-read-directory dish-refresh
  dish-rename-current-interactive dish-rename-entry dish-rename-marked
  dish-rename-names dish-sort dish-sort-cycle dish-toggle-marks dish-unmark
  dish-unmark-all dish-unmark-backward dish-up-directory)
