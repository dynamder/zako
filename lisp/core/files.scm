;;; files.scm --- visiting, saving and loading files.

(require "util.scm")
(require "messages.scm")
(require "buffer.scm")

(define (expand-file-name path) (%expand-file-name path))
(define (file-exists? path) (%file-exists? path))
(define (file-directory? path) (%file-directory? path))
(define (default-directory) (%getcwd))
(define (directory-files path) (vector->list (%read-directory path)))
(define (make-directory path) (%make-directory path))
(define (basename path) (%basename path))
(define (dirname path) (%dirname path))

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
  basename default-directory dirname directory-files expand-file-name
  file-directory? file-exists? insert-file-contents load-scheme-file
  make-directory save-buffer-to-file save-current-buffer stale-file-error?
  visit-file)
