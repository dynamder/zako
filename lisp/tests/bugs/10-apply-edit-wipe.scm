;;; BUG: `workspace/applyEdit` must not load and rewrite files outside the
;;; workspace; a server can otherwise truncate a file that the user later saves.

(bug-start "10-apply-edit-wipe")
(define dir (bug-dir "wipe"))
(define file (string-append dir "doc.txt"))
(define secret (bug-outside-path))
(bug-write file "abcdef\n")

(set-buffer (visit-file file))
(define status (bug-lsp-start "bug10" "wipe" (string-append dir "lsp.log") (list secret)))
(bug-wait 800)

(check "outside file is not opened as a buffer"
       0
       (bug-count-buffers-with-suffix (basename secret)))
(display (string-append "STATUS " (value->string status) "\n"))
