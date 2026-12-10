;;; BUG: a server must not be able to make the editor read (and send back) a
;;; file outside the workspace through `workspace/applyEdit`.
;;; Today the editor loads the file and `didOpen` sends its full text to the
;;; server, which is an arbitrary file read / exfiltration primitive.

(bug-start "09-apply-edit-exfiltration")
(define dir (bug-dir "exfil"))
(define file (string-append dir "doc.txt"))
(define secret (bug-outside-path))
(define secret-text (bug-outside-text))
(bug-write file "abcdef\n")

(set-buffer (visit-file file))
(define log (string-append dir "lsp.log"))
(define status (bug-lsp-start "bug09" "exfil" log (list secret)))
(bug-wait 800)

(check "outside file content never reaches the server"
       #f
       (string-contains? (bug-log-text log) secret-text))
(check "no buffer visits the outside file"
       0
       (bug-count-buffers-with-suffix (basename secret)))
(display (string-append "STATUS " (value->string status) "\n"))
