;;; Same-file `documentChanges` entries apply in order even when they overlap.
;;; Entry 2 replaces the first character produced by entry 1.

(test-start "workspace-edit-overlap")
(define dir (test-dir "seq-overlap"))
(define file (string-append dir "doc.txt"))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define status (test-lsp-start "bug08b" "seq-overlap" (string-append dir "lsp.log") '()))
(test-wait 700)
(check "sequential overlapping ranges" "Bbcdef\n" (buffer-text (current-buffer)))
(display (string-append "STATUS " (value->string status) "\n"))
