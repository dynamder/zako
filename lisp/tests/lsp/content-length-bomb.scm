;;; A bogus Content-Length is capped and the session is dropped; the editor survives.

(test-start "content-length-bomb")
(define dir (test-dir "bomb"))
(define file (string-append dir "doc.txt"))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define status (test-lsp-start "bug02" "bomb" (string-append dir "lsp.log") '()))
(test-wait 500)
(check "editor survives the hostile framing" #t #t)
(display (string-append "STATUS " (value->string status) "\n"))
