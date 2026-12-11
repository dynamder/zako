;;; An over-nested response does not kill the LSP session.

(test-start "deep-json-response")
(define dir (test-dir "deep"))
(define file (string-append dir "doc.txt"))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define log (string-append dir "lsp.log"))
(define status (test-lsp-start "bug24" "deep" log '()))
(test-wait 500)
(folds)
(test-wait 300)

(check "session still serves requests after a malformed message"
       #t
       (string-contains? (test-log-text log) "REQ textDocument/foldingRange"))
(display (string-append "STATUS " (value->string status) "\n"))
