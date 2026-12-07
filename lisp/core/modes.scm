;;; modes.scm --- major modes as buffer-local state.

(define-buffer-local major-mode 'fundamental-mode)
(define-buffer-local mode-name "Fundamental")
(define-buffer-local comment-start "# ")

(define (set-major-mode! symbol name)
  (set-buffer-local! 'major-mode symbol)
  (set-buffer-local! 'mode-name name)
  (%set-mode-name! (current-buffer) name)
  (run-hooks 'after-change-major-mode-hook))

(define-syntax define-derived-mode
  (syntax-rules ()
    [(_ name label body ...)
     (define (name)
       (set-major-mode! 'name label)
       body ...)]))

(define-derived-mode fundamental-mode "Fundamental")
(define-derived-mode text-mode "Text")
(define-derived-mode prog-mode "Prog")
(define-derived-mode scheme-mode "Scheme"
  (setq-local comment-start "; "))

(define (auto-mode-for path)
  (cond
    ((string-suffix? ".scm" path) scheme-mode)
    ((string-suffix? ".ss" path) scheme-mode)
    ((string-suffix? ".sld" path) scheme-mode)
    ((string-suffix? ".md" path) text-mode)
    ((string-suffix? ".txt" path) text-mode)
    ((string-suffix? ".rs" path) prog-mode)
    ((string-suffix? ".py" path) prog-mode)
    (else fundamental-mode)))

(define (set-auto-mode)
  (let ((path (buffer-file-name (current-buffer))))
    ((auto-mode-for (if path path "")))))

;; v1 has no highlighting; scheme-mode only sets buffer-local policy.
(define (font-lock-mode . ignored) #t)
