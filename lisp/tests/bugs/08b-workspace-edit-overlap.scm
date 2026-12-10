;;; BUG: same-file `documentChanges` entries are applied in order.
;;; Entry 2 replaces the first character of the text produced by entry 1, so the
;;; result is "Bbcdef" (today this is rejected as an overlap).

(bug-start "08b-workspace-edit-overlap")
(define dir (bug-dir "seq-overlap"))
(define file (string-append dir "doc.txt"))
(bug-write file "abcdef\n")

(set-buffer (visit-file file))
(define status (bug-lsp-start "bug08b" "seq-overlap" (string-append dir "lsp.log") '()))
(bug-wait 700)
(check "sequential overlapping ranges" "Bbcdef\n" (buffer-text (current-buffer)))
(display (string-append "STATUS " (value->string status) "\n"))
