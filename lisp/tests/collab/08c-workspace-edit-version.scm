;;; BUG: the second same-file entry carries the version produced by the first
;;; one (v+1); that is legal and must be applied, not rejected as conflicting.

(test-start "08c-workspace-edit-version")
(define dir (test-dir "seq-versions"))
(define file (string-append dir "doc.txt"))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define status (test-lsp-start "bug08c" "seq-versions" (string-append dir "lsp.log") '()))
(test-wait 700)
(check "versioned sequential entries" "X-Yabcdef\n" (buffer-text (current-buffer)))
(display (string-append "STATUS " (value->string status) "\n"))
