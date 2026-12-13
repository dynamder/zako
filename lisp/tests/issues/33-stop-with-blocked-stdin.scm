;;; Regression for #33: a server that stops reading stdin blocks `lsp-stop`
;;; forever because the write holds the stdin lock.

(test-start "stop-with-blocked-stdin")
(define dir (test-dir "blocked-stdin"))
(define file (string-append dir "doc.txt"))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define status (test-lsp-start "issue33" "no-read" (string-append dir "lsp.log") '()))
(display (string-append "START " (value->string status) "\n"))
(test-wait 400)

(delete-region 0 (point-max))
(insert (make-string 2000000 #\a))
(%redisplay)
(%sleep-ms 1000)

(display "BEFORE-STOP\n")
(define start (%now-ms))
(lsp-stop)
(define elapsed (- (%now-ms) start))
(display (string-append "POSTSTOP " (number->string elapsed) "\n"))

(check "lsp-stop returns with a blocked stdin pipe" #t (< elapsed 5000))
