;;; BUG: the second same-file entry carries the version produced by the first
;;; one (v+1); that is legal and must be applied, not rejected as conflicting.

(bug-start "08c-workspace-edit-version")
(define dir (bug-dir "seq-versions"))
(define file (string-append dir "doc.txt"))
(bug-write file "abcdef\n")

(set-buffer (visit-file file))
(define status (bug-lsp-start "bug08c" "seq-versions" (string-append dir "lsp.log") '()))
(bug-wait 700)
(check "versioned sequential entries" "X-Yabcdef\n" (buffer-text (current-buffer)))
(display (string-append "STATUS " (value->string status) "\n"))
