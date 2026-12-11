;;; BUG: `workspace/applyEdit` must not load and rewrite files outside the
;;; workspace; a server can otherwise truncate a file that the user later saves.

(test-start "10-apply-edit-wipe")
(define dir (test-dir "wipe"))
(define file (string-append dir "doc.txt"))
(define secret (test-outside-path))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define status (test-lsp-start "bug10" "wipe" (string-append dir "lsp.log") (list secret)))
(test-wait 800)

(check "outside file is not opened as a buffer"
       0
       (test-count-buffers-with-suffix (basename secret)))
(display (string-append "STATUS " (value->string status) "\n"))
