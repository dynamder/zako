;;; LSP folding ranges are clamped with source line numbers, not display
;;; lines.


(define dir (test-dir "vfold"))
(define file (string-append dir "doc.txt"))
(test-write file "a\nb\nc\nd\ne\nf\n")
(set-buffer (visit-file file))
(define status (test-lsp-start "case37" "vfold"
                               (string-append dir "lsp.log") '()))
(test-wait 600)
;; Hide source lines 0-1. The source still has 7 lines; the display has 5.
(%virtual-replace (current-buffer) 0 4 "" "fold" #f #t)
(check "display line count" 5 (%buffer-line-count (current-buffer)))
(check "source fold survives the display clamp" 1
       (vector-length (%lsp-folds (current-buffer))))
