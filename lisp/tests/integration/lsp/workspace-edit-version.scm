;;; A same-file entry may carry the version produced by the previous entry.
;;; That is legal and must be applied, not rejected as conflicting.

(test-start "workspace-edit-version")
(define dir (test-dir "seq-versions"))
(define file (string-append dir "doc.txt"))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define status (test-lsp-start "bug08c" "seq-versions" (string-append dir "lsp.log") '()))
(test-wait 700)
(check "versioned sequential entries" "X-Yabcdef\n" (buffer-text (current-buffer)))
(display (string-append "STATUS " (value->string status) "\n"))
