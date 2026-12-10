;;; BUG: a hostile Content-Length must not abort the editor.
;;; A language server may send a bogus length; the client must cap it and drop
;;; the session instead of allocating it and aborting the process.

(bug-start "02-content-length-bomb")
(define dir (bug-dir "bomb"))
(define file (string-append dir "doc.txt"))
(bug-write file "abcdef\n")

(set-buffer (visit-file file))
(define status (bug-lsp-start "bug02" "bomb" (string-append dir "lsp.log") '()))
(bug-wait 500)
(check "editor survives the hostile framing" #t #t)
(display (string-append "STATUS " (value->string status) "\n"))
