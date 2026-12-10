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

;;; Queries are a list of `(name . source)` pairs. A source ending in `.scm` is
;;; read relative to the session directory; anything else is inline query text.
;;; Servers are vectors:
;;;   #(name command args root-markers language-id [auto-start timeout
;;;     settings-json initialization-options-json])
;;;
;;; `grammar` is either a builtin name ("scheme") or a dynamic library path:
;;;   "/path/libtree-sitter-json.so"          symbol derived from the file name
;;;   "/path/custom.dll|tree_sitter_json"     explicit exported symbol
;;; A grammar library is native code and is trusted like any other extension.
(define (define-language id lsp-language-id grammar file-types queries capture-faces servers)
  (if (%register-language id lsp-language-id grammar file-types queries capture-faces servers)
      id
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

(register-command! 'language-health "Show language/query errors." language-health)
(register-command! 'check-syntax "Jump to the first tree-sitter error." check-syntax)

(provide check-syntax define-language language-health language-id language-profiles)
