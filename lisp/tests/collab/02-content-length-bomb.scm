;;; BUG: a hostile Content-Length must not abort the editor.
;;; A language server may send a bogus length; the client must cap it and drop
;;; the session instead of allocating it and aborting the process.

(test-start "02-content-length-bomb")
(define dir (test-dir "bomb"))
(define file (string-append dir "doc.txt"))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define status (test-lsp-start "bug02" "bomb" (string-append dir "lsp.log") '()))
(test-wait 500)
(check "editor survives the hostile framing" #t #t)
(display (string-append "STATUS " (value->string status) "\n"))
