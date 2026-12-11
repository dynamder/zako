;;; BUG: same-file `documentChanges` entries are applied in order.
;;; Entry 1 inserts "XYZ" at 0 (text becomes "XYZabcdef"); entry 2 inserts "-"
;;; at index 1 of *that* text, so the result is "X-YZabcdef".

(test-start "08a-workspace-edit-order")
(define dir (test-dir "seq-inserts"))
(define file (string-append dir "doc.txt"))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define status (test-lsp-start "bug08a" "seq-inserts" (string-append dir "lsp.log") '()))
(test-wait 700)
(check "sequential documentChanges" "X-YZabcdef\n" (buffer-text (current-buffer)))
(display (string-append "STATUS " (value->string status) "\n"))
