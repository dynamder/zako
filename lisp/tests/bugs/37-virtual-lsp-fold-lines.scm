;;; BUG: %lsp-folds clamps source folding ranges with the display line count,
;;; so a valid range below a folded region is dropped.

(bug-start "37-virtual-lsp-fold-lines")
(define dir (test-dir "vfold"))
(define file (string-append dir "doc.txt"))
(test-write file "a\nb\nc\nd\ne\nf\n")
(set-buffer (visit-file file))
(define status (bug-lsp-start "bug37" "vfold"
                               (string-append dir "lsp.log") '()))
(test-wait 600)
;; Hide source lines 0-1. The source still has 7 lines; the display has 5.
(%virtual-replace (current-buffer) 0 4 "" "fold" #f #t)
(check "display line count" 5 (%buffer-line-count (current-buffer)))
(check "source fold survives the display clamp" 1
       (vector-length (%lsp-folds (current-buffer))))
