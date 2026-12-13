;;; Regression for #51: a failed workspace/applyEdit partially modifies buffers.

(test-start "failed-apply-edit-is-atomic")
(define dir (test-dir "partial-invalid"))
(define file (string-append dir "doc.txt"))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define log (string-append dir "lsp.log"))
(test-write log "")
(define status (test-lsp-start "issue51" "partial-invalid" log '()))
(display (string-append "START " (value->string status) "\n"))

(define (log-has? needle) (string-contains? (test-log-text log) needle))
(let loop ((n 0))
  (if (and (< n 100) (not (log-has? "\"applied\":")))
      (begin (%sleep-ms 20) (%redisplay) (loop (+ n 1)))
      #t))

(display (string-append "EDIT-ECHO " (current-message) "\n"))
(define reported-rejected? (log-has? "\"applied\": false"))
(display (string-append "SERVER-REJECTED " (if reported-rejected? "yes" "no") "\n"))
(check "the failed edit is answered" #t (log-has? "\"applied\":"))
(check "failed edit leaves the buffer unchanged" "abcdef\n" (buffer-text (current-buffer)))
(check "the edit is reported as rejected" #t reported-rejected?)
