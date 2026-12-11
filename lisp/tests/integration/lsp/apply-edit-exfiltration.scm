;;; A server cannot make the editor read (or send back) a file outside the
;;; workspace through `workspace/applyEdit`.

(test-start "apply-edit-exfiltration")
(define dir (test-dir "exfil"))
(define file (string-append dir "doc.txt"))
(define secret (test-outside-path))
(define secret-text (test-outside-text))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define log (string-append dir "lsp.log"))
(define status (test-lsp-start "bug09" "exfil" log (list secret)))
(test-wait 800)

(check "outside file content never reaches the server"
       #f
       (string-contains? (test-log-text log) secret-text))
(check "no buffer visits the outside file"
       0
       (test-count-buffers-with-suffix (basename secret)))
(display (string-append "STATUS " (value->string status) "\n"))
