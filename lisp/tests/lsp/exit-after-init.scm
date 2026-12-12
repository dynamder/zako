;;; A server that dies after the handshake is echoed and its exit stays
;;; visible in `lsp-status` instead of looking like a running session.

(test-start "lsp-exit-after-init")
(define dir (test-dir "lsp-exit-after-init"))
(define file (string-append dir "doc.txt"))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define start (test-lsp-start "dying" "exit-after-init" (string-append dir "lsp.log") '()))
(check "start succeeds" #t (string-prefix? "running" start))

(test-wait 500)
(check "exit is echoed" #t (string-contains? (%frame-snapshot) "LSP: dying exited"))
(check "status keeps the exit" #t (string-prefix? "LSP: dying exited" (%lsp-status)))
(check "stderr line is kept" #t (string-contains? (%lsp-status) "dying on purpose"))
