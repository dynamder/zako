;;; Regression for #31: workspace/applyEdit is O(N^2) across URIs and freezes
;;; the owner thread.

(test-start "many-uri-workspace-edit")
(define dir (test-dir "many-uris"))
(define file (string-append dir "doc.txt"))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define log (string-append dir "lsp.log"))
(test-write log "")
(define status
  (test-lsp-start "issue31" "many-uris" log
                  (list (expand-file-name dir) "1000")))
(display (string-append "START " (value->string status) "\n"))

;; The first redisplay queues the didOpen; the server answers with the edit.
;; Time every redisplay from there until the server logs the editor's reply,
;; so neither the sync batch delay nor a late arrival hides the apply cost.
(define start (%now-ms))
(%redisplay)
(let loop ((n 0))
  (if (and (< n 200)
           (not (string-contains? (test-log-text log) "\"applied\": true")))
      (begin (%sleep-ms 20) (%redisplay) (loop (+ n 1)))
      #t))
(define elapsed (- (%now-ms) start))
(display (string-append "APPLY-ELAPSED " (number->string elapsed) "\n"))

(define applied? (string-contains? (test-log-text log) "\"applied\": true"))
(display (string-append "SERVER-APPLIED " (if applied? "yes" "no") "\n"))
(check "many-URI apply does not freeze the owner thread" #t (< elapsed 2000))
(check "many-URI edit applied" #t applied?)
