;;; BUG: one malformed (over-nested) response must not kill the LSP session.
;;; After the server sends a 300-deep documentSymbol result, a later
;;; `textDocument/foldingRange` request must still reach the server.

(bug-start "24-deep-json-kills-session")
(define dir (bug-dir "deep"))
(define file (string-append dir "doc.txt"))
(bug-write file "abcdef\n")

(set-buffer (visit-file file))
(define log (string-append dir "lsp.log"))
(define status (bug-lsp-start "bug24" "deep" log '()))
(bug-wait 500)
(folds)
(bug-wait 300)

(check "session still serves requests after a malformed message"
       #t
       (string-contains? (bug-log-text log) "REQ textDocument/foldingRange"))
(display (string-append "STATUS " (value->string status) "\n"))
