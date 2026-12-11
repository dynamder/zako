;;; BUG: one file must have one buffer. The server addresses the open file
;;; through a `..` path alias; the editor currently opens a second buffer for
;;; the same file, so the two buffers clobber each other on save.

(test-start "11-path-alias-duplicate-buffer")
(define dir (test-dir "dup/work"))
(define file (string-append dir "edit.txt"))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define status (test-lsp-start "bug11" "dup-buffer" (string-append dir "../lsp.log") '()))
(test-wait 800)

(check "one buffer per file" 1 (test-count-buffers-with-suffix "edit.txt"))
(display (string-append "STATUS " (value->string status) "\n"))
