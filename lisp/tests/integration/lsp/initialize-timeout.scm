;;; A server that never answers `initialize` times out instead of blocking the
;;; owner thread.

(test-start "initialize-timeout")
(define dir (test-dir "silent"))
(define file (string-append dir "doc.txt"))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define start (%now-ms))
(define status (test-lsp-start "bug23" "silent" (string-append dir "lsp.log") '()))
(define elapsed (- (%now-ms) start))

(check "initialize fails within the configured timeout" #t (< elapsed 4000))
(check "initialize failure is reported" #t (string-prefix? "ERR" status))
(display (string-append "ELAPSED " (number->string elapsed) "\n"))
