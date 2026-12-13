;;; Regression for #32: definition targets outside the workspace are opened and
;;; their full text is synced back to the server.

(test-start "definition-outside-workspace")
(define dir (test-dir "definition-outside"))
(define file (string-append dir "doc.txt"))
(define secret (test-outside-path))
(define secret-text (test-outside-text))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define log (string-append dir "lsp.log"))
(test-write log "")
(define status (test-lsp-start "issue32" "definition-outside" log (list secret)))
(display (string-append "START " (value->string status) "\n"))
(test-wait 500)

(goto-char 0)
(lsp-goto-definition)
(display (string-append "DEFINITION " (current-message) "\n"))
(test-wait 1500)

(check "outside file text never reaches the server"
       #f
       (string-contains? (test-log-text log) secret-text))
(check "no buffer visits the outside file"
       0
       (test-count-buffers-with-suffix (basename secret)))
