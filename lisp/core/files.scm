;;; files.scm --- visiting, saving and loading files.

(require "util.scm")
(require "messages.scm")
(require "buffer.scm")
(require "completion.scm")

(define (expand-file-name path) (%expand-file-name path))
(define (file-exists? path) (%file-exists? path))
(define (file-directory? path) (%file-directory? path))
(define (default-directory) (%getcwd))
(define (directory-files path) (vector->list (%read-directory path)))
(define (make-directory path) (%make-directory path))
(define (basename path) (%basename path))
(define (dirname path) (%dirname path))
(define (normalize-path path) (%normalize-path path))
(define (path-join base child) (%path-join base child))
(define (file-stat path) (%file-stat path))
(define (delete-path path recursive) (%delete-path path recursive))
(define (rename-path source target) (%rename-path source target))
(define (copy-path source target) (%copy-path source target))

(define (path-completion-separator directory)
  (if (string-contains? directory "\\") "\\" "/"))

(define (path-completion-label directory entry)
  (cond
    ((string=? directory "") entry)
    ((or (string-suffix? "/" directory)
         (string-suffix? "\\" directory))
     (string-append directory entry))
    (else
     (string-append directory (path-completion-separator directory) entry))))

(define (path-directory-part input)
  (if (or (string-suffix? "/" input)
          (string-suffix? "\\" input))
      (let ((parent (dirname input))
            (leaf (basename input)))
        (if (string=? parent "")
            leaf
            (path-completion-label parent leaf)))
      (dirname input)))

(define (file-path-candidates input)
  (let* ((directory (path-directory-part input))
         (full-directory (expand-file-name directory)))
    (if (file-directory? full-directory)
        (map (lambda (entry)
               (let ((label (path-completion-label directory entry)))
                 (completion-item label label "" "")))
             (directory-files full-directory))
        '())))

(define (file-path-completion-provider)
  file-path-candidates)

(define (visit-file path)
  (let* ((full (expand-file-name path))
         (buffer (%find-file full)))
    (set-buffer buffer)
    buffer))

(define (stale-file-error? error)
  (string-prefix? "file changed on disk" (value->string error)))

(define (save-current-buffer . options)
  (let* ((buffer (current-buffer))
         (file (buffer-file-name buffer))
         (force (if (null? options) #f (car options))))
    (if file
        (let ((written (if force
                           (%buffer-save-force! buffer)
                           (%buffer-save! buffer))))
          (message (string-append "Wrote " file))
          written)
        #f)))

(define (save-buffer-to-file path)
  (let ((written (%buffer-save-as! (current-buffer) (expand-file-name path))))
    (message (string-append "Wrote " path))
    written))

(define (insert-file-contents path)
  (let ((count (%buffer-insert-file! (current-buffer) (expand-file-name path))))
    (message (string-append "Inserted " path))
    count))

(define (load-scheme-file path)
  (with-handler
    (lambda (error)
      (error-message (string-append "Load error: " (value->string error))))
    (let ((full (expand-file-name path)))
      (%ensure-file-depth full)
      (load full))
    (message (string-append "Loaded " path))))

(provide
  basename copy-path default-directory delete-path dirname directory-files
  expand-file-name file-directory? file-exists? file-path-candidates
  file-path-completion-provider file-stat insert-file-contents load-scheme-file
  make-directory normalize-path path-completion-separator path-join rename-path
  save-buffer-to-file
  save-current-buffer stale-file-error? visit-file)
