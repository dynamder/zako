;;; Huge LSP line numbers are clamped or dropped, never wrapped into a negative
;;; row.

(test-start "fold-line-wrap")
(define dir (test-dir "foldhuge"))
(define file (string-append dir "doc.txt"))
(test-write file "abcdef\n")

(set-buffer (visit-file file))
(define status (test-lsp-start "bug25" "foldhuge" (string-append dir "lsp.log") '()))
(test-wait 500)
(define rows (folds))
(define (sane? row)
  (and (>= (vector-ref row 0) 0)
       (>= (vector-ref row 1) (vector-ref row 0))
       (< (vector-ref row 1) 1000000)))
(check "fold rows are sane" #t (and (not (null? rows)) (not (memq #f (map sane? rows)))))
(display (string-append "FOLDS " (value->string rows) "\n"))
