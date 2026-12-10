;;; languages.scm --- register language profiles and inspect language health.
;;;
;;; A profile is policy: file types, grammar reference, named queries,
;;; capture→face mapping and language servers. The Rust side only validates and
;;; stores it; parsing and query execution stay generic.

(require "util.scm")
(require "vars.scm")
(require "messages.scm")
(require "buffer.scm")
(require "modes.scm")
(require "minibuffer.scm")

;;; Queries are a list of `(name . source)` pairs. A source ending in `.scm` is
;;; read relative to the session directory; anything else is inline query text.
;;; Servers are vectors:
;;;   #(name command args language-id [auto-start timeout settings-json
;;;     initialization-options-json])
;;; Workspace roots are global: the session cwd, or its enclosing git root.
;;;
;;; `grammar` is either a builtin name ("scheme") or a dynamic library path:
;;;   "/path/libtree-sitter-json.so"          symbol derived from the file name
;;;   "/path/custom.dll|tree_sitter_json"     explicit exported symbol
;;; A grammar library is native code and is trusted like any other extension.
(define (define-language id lsp-language-id grammar file-types queries capture-faces servers)
  (if (%register-language id lsp-language-id grammar file-types queries capture-faces servers)
      id
      #f))

;; Injection queries often name a language differently from its profile id.
(define (define-language-alias alias language)
  (if (%register-language-alias alias language)
      alias
      #f))

(define (language-id)
  (%language-id (current-buffer)))

(define (language-profiles)
  (vector->list (%language-profiles)))

(define (language-health)
  (let ((health (%language-health)))
    (if (= (vector-length health) 0)
        (message "Language: OK")
        (let loop ((index 0) (text "Language errors:"))
          (if (>= index (vector-length health))
              (message text)
              (let ((row (vector-ref health index)))
                (loop (+ index 1)
                      (string-append text
                                     (if (= index 0) " " "\n  ")
                                     (vector-ref row 0)
                                     ": "
                                     (vector-ref row 1)))))))))

(define (check-syntax)
  (let ((errors (%syntax-errors (current-buffer))))
    (if (= (vector-length errors) 0)
        (message "Syntax: OK")
        (let* ((first (vector-ref errors 0))
               (start (vector-ref first 0)))
          (goto-char start)
          (message (string-append "Syntax: "
                                  (vector-ref first 3)
                                  " at line "
                                  (number->string (line-number-at-pos start))))))))

;; --- typed consumers ------------------------------------------------------

;; The LSP extension installs these hooks after core load. With no extension,
;; or with no server for the buffer, the tree-sitter source below is used.
(define *lsp-folds-source* #f)
(define *lsp-symbols-source* #f)
(define *lsp-symbol-at-source* #f)

(define (set-lsp-folds-source! source)
  (set! *lsp-folds-source* source))

(define (set-lsp-symbols-source! source)
  (set! *lsp-symbols-source* source))

(define (set-lsp-symbol-at-source! source)
  (set! *lsp-symbol-at-source* source))

(define (folds)
  (or (and *lsp-folds-source* (*lsp-folds-source*))
      (vector->list (%folds (current-buffer)))))

(define (textobjects)
  (vector->list (%textobjects (current-buffer) -1)))

(define (symbols)
  (or (and *lsp-symbols-source* (*lsp-symbols-source*))
      (vector->list (%symbols (current-buffer)))))

(define (symbol-at position)
  (or (and *lsp-symbol-at-source* (*lsp-symbol-at-source* position))
      (%symbol-at (current-buffer) position)))

(define (string-member? text items)
  (cond ((null? items) #f)
        ((string=? text (car items)) #t)
        (else (string-member? text (cdr items)))))

(define (textobject-names)
  (let loop ((rows (textobjects)) (names '()))
    (if (null? rows)
        (reverse names)
        (let ((name (vector-ref (car rows) 0)))
          (if (string-member? name names)
              (loop (cdr rows) names)
              (loop (cdr rows) (cons name names)))))))

(define (mark-textobject-command inner)
  (let ((names (textobject-names)))
    (if (null? names)
        (message "No text objects in this buffer")
        (let* ((object (completing-read "Text object: " "" names))
               (range (%textobject-at (current-buffer) (point) object inner)))
          (if (= (vector-length range) 0)
              (message (string-append "No "
                                      (if inner "inner" "outer")
                                      " "
                                      object
                                      " at point"))
              (begin
                (%set-buffer-mark! (current-buffer) (vector-ref range 0))
                (goto-char (vector-ref range 1))
                (message (string-append "Marked " object))))))))

(define (mark-textobject)
  (mark-textobject-command #f))

(define (mark-textobject-inner)
  (mark-textobject-command #t))

(define (mark-symbol)
  (let ((symbol (symbol-at (point))))
    (if (= (vector-length symbol) 0)
        (message "No symbol at point")
        (begin
          (%set-buffer-mark! (current-buffer) (vector-ref symbol 2))
          (goto-char (vector-ref symbol 3))
          (message (string-append "Marked " (vector-ref symbol 0)))))))

(define (show-folds)
  (message (string-append "Folds: " (number->string (length (folds))))))

(define (show-symbols)
  (message (string-append "Symbols: " (number->string (length (symbols))))))

(register-command! 'language-health "Show language/query errors." language-health)
(register-command! 'check-syntax "Jump to the first tree-sitter error." check-syntax)
(register-command! 'mark-textobject "Mark a text object at point." mark-textobject)
(register-command! 'mark-textobject-inner "Mark the inner text object at point."
                   mark-textobject-inner)
(register-command! 'mark-symbol "Mark the symbol at point." mark-symbol)
(register-command! 'show-folds "Show the number of foldable ranges." show-folds)
(register-command! 'show-symbols "Show the number of symbols." show-symbols)

(provide check-syntax define-language define-language-alias folds language-health
         language-id language-profiles mark-symbol mark-textobject
         mark-textobject-inner set-lsp-folds-source! set-lsp-symbol-at-source!
         set-lsp-symbols-source! show-folds show-symbols symbol-at symbols
         textobject-names textobjects)
