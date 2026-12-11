;;; One file has one buffer, even when the server addresses it through a `..`
;;; path alias.

(test-start "workspace-edit-path-alias")
(define dir (test-dir "dup/work"))
(define file (string-append dir "edit.txt"))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define status (test-lsp-start "bug11" "dup-buffer" (string-append dir "../lsp.log") '()))
(test-wait 800)

(check "one buffer per file" 1 (test-count-buffers-with-suffix "edit.txt"))
(display (string-append "STATUS " (value->string status) "\n"))
