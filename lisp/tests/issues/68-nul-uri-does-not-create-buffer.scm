;;; Regression for #68: a percent-encoded NUL in a file URI creates a phantom
;;; buffer and reports success.

(test-start "nul-uri-does-not-create-buffer")
(define dir (test-dir "nul-uri"))
(define file (string-append dir "doc.txt"))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define log (string-append dir "lsp.log"))
(test-write log "")
(define status
  (test-lsp-start "issue68" "nul-uri" log (list (expand-file-name dir))))
(display (string-append "START " (value->string status) "\n"))

(define (log-has? needle) (string-contains? (test-log-text log) needle))
(let loop ((n 0))
  (if (and (< n 100) (not (log-has? "\"applied\":")))
      (begin (%sleep-ms 20) (%redisplay) (loop (+ n 1)))
      #t))

(display (string-append "EDIT-ECHO " (current-message) "\n"))
(define reported-applied? (log-has? "\"applied\": true"))
(display (string-append "SERVER-APPLIED " (if reported-applied? "yes" "no") "\n"))
(check "the NUL edit is answered" #t (log-has? "\"applied\":"))
(check "a %00 URI does not create a phantom buffer"
       0
       (test-count-buffers-with-suffix "name.txt"))
(check "the NUL edit is not reported as applied" #f reported-applied?)
