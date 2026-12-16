;;; modes.scm --- major/minor modes, buffer-local policy and shared editing
;;; helpers.

(require "util.scm")
(require "vars.scm")
(require "messages.scm")
(require "hooks.scm")
(require "keymap.scm")
(require "buffer.scm")
(require "virtuals.scm")

(define-buffer-local major-mode 'fundamental-mode)
(define-buffer-local mode-name "Fundamental")
(define-buffer-local comment-start "#")
(define-buffer-local indent-line-function #f)

(define (set-major-mode! symbol name)
  (set-buffer-local! 'major-mode symbol)
  (set-buffer-local! 'mode-name name)
  ;; A new major mode starts from the global map and the generic editing
  ;; policy; the mode body installs its own local map and indent function.
  (set-buffer-local! '*local-keymap* #f)
  (set-buffer-local! 'indent-line-function #f)
  (set-buffer-local! 'comment-start "#")
  (set-buffer-local! '*minor-modes* '())
  (%set-mode-name! (current-buffer) name))

(define-syntax define-derived-mode
  (syntax-rules ()
    [(_ name label body ...)
     (define (name)
       (set-major-mode! 'name label)
       body ...
       (run-hooks 'after-change-major-mode-hook))]))

(define-derived-mode fundamental-mode "Fundamental")
(define-derived-mode text-mode "Text")
(define-derived-mode prog-mode "Prog")

;; The Scheme mode is named after the `.scm` convention. `scheme-mode` stays
;; as an alias for older init files and documentation.
(define-derived-mode scm-mode "Scheme"
  (setq-local comment-start ";")
  ;; The grammar is a buffer-local decision, not a global default.
  (%set-buffer-language! (current-buffer) "scheme")
  (run-hooks 'scm-mode-hook))

(define scheme-mode scm-mode)
(define scm scm-mode)

;; --- minor modes ---------------------------------------------------------

(define-buffer-local *minor-modes* '())

(define (minor-mode-enabled? symbol)
  (let ((entry (assq symbol (*minor-modes*))))
    (if entry (cdr entry) #f)))

(define (set-minor-mode! symbol enabled)
  (set-buffer-local! '*minor-modes*
                     (cons (cons symbol (if enabled #t #f))
                           (alist-remove symbol (*minor-modes*))))
  (if enabled #t #f))

(define (toggle-minor-mode! symbol)
  (set-minor-mode! symbol (not (minor-mode-enabled? symbol))))

(define-syntax define-minor-mode
  (syntax-rules ()
    [(_ name label)
     (begin
       (define (name . args)
         (let ((enabled (if (null? args)
                            (not (minor-mode-enabled? 'name))
                            (car args))))
           (set-minor-mode! 'name enabled)
           (message (string-append label (if enabled " enabled" " disabled")))
           (run-hooks 'minor-mode-hook)
           enabled))
       (register-command! 'name (string-append "Toggle " label ".")))]))

;; --- electric editing ----------------------------------------------------

(define (pair-close character)
  (cond
    ((string=? character "(") ")")
    ((string=? character "[") "]")
    ((string=? character "\"") "\"")
    (else #f)))

(define (pair-allowed-at-point?)
  (let ((next (buffer-char-at (point))))
    (or (string=? next "")
        (string-whitespace? next)
        (string=? next ")")
        (string=? next "]")
        (string=? next ";")
        (string=? next "\""))))

(define (electric-pair-insert-char character)
  (if (point-region (current-buffer))
      (begin (insert character) #t)
      (let* ((state (%parse-partial-sexp (current-buffer) (point)))
             (in-string (vector-ref state 2))
             (in-comment (vector-ref state 3))
             (close (pair-close character)))
        (cond
          ;; Inside a comment or string everything is literal. A quote inside a
          ;; string closes it instead of starting a new pair.
          ((or in-comment (and in-string (not (string=? character "\""))))
           (insert character))
          ((and (string=? character "\"") in-string)
           (insert character))
          ((and close (pair-allowed-at-point?))
           (insert character)
           (let ((after-open (point)))
             (insert close)
             (goto-char after-open)))
          (else
           (insert character)))
        #t)))

(define (electric-pair-close-skip? character)
  (and (not (point-region (current-buffer)))
       (let ((state (%parse-partial-sexp (current-buffer) (point)))
             (next (buffer-char-at (point))))
         (and (not (vector-ref state 3))
              (string=? next character)
              (or (and (or (string=? character ")") (string=? character "]"))
                       (not (vector-ref state 2)))
                  (and (string=? character "\"")
                       (vector-ref state 2)))))))

(define (electric-pair-delete-backward)
  (and (not (point-region (current-buffer)))
       (> (point) 0)
       (< (point) (point-max))
       (let ((state (%parse-partial-sexp (current-buffer) (point))))
         (and (not (vector-ref state 2))
              (not (vector-ref state 3))
              (let* ((before (buffer-char-at (- (point) 1)))
                     (after (buffer-char-at (point)))
                     (close (pair-close before)))
                (if (and close (string=? after close))
                    (begin
                      (delete-region (- (point) 1) (+ (point) 1))
                      #t)
                    #f))))))

(define-minor-mode electric-pair-mode "Electric pairs")
(define-minor-mode electric-indent-mode "Electric indent")

;; --- automatic major mode ------------------------------------------------

;;; The extension is not authoritative: file types come from the registered
;;; language profile, and this alist only says which major mode to enter.
(define auto-mode-alist
  (list (cons "scheme" scm-mode)))

(define (auto-mode-for path)
  (let ((language (%language-for-path path)))
    (cond
      ((and (string? language) (not (string=? language "")))
       (let ((entry (assoc language auto-mode-alist)))
         (if entry (cdr entry) prog-mode)))
      ((string-suffix? ".md" path) text-mode)
      ((string-suffix? ".txt" path) text-mode)
      (else fundamental-mode))))

(define (auto-mode-path)
  (let ((file (buffer-file-name (current-buffer))))
    (if file file (buffer-name (current-buffer)))))

(define (set-auto-mode)
  ((auto-mode-for (auto-mode-path))))

;; A newly created buffer has no visited file; use its name for the initial
;; mode guess (a buffer literally named `foo.scm` should be editable as
;; Scheme). Existing buffers keep whatever mode they already have.
(define (maybe-set-auto-mode-for-name)
  (if (eq? (major-mode) 'fundamental-mode)
      (set-auto-mode)
      #f))

;; v1 has no highlighting; scm-mode only sets buffer-local policy.
(define (font-lock-mode . ignored) #t)

(provide
  auto-mode-alist comment-start define-minor-mode electric-indent-mode
  electric-pair-close-skip? electric-pair-delete-backward
  electric-pair-insert-char electric-pair-mode fundamental-mode
  indent-line-function major-mode maybe-set-auto-mode-for-name
  minor-mode-enabled? mode-name scm-mode set-auto-mode set-major-mode!)
