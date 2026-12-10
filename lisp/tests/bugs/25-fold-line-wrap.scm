;;; BUG: LSP line numbers are `u64`; converting them through `usize -> isize`
;;; silently wraps `18446744073709551615` to `-1`. Fold rows must stay inside
;;; the buffer's line count (or be dropped), never become negative.

(bug-start "25-fold-line-wrap")
(define dir (bug-dir "foldhuge"))
(define file (string-append dir "doc.txt"))
(bug-write file "abcdef\n")

(set-buffer (visit-file file))
(define status (bug-lsp-start "bug25" "foldhuge" (string-append dir "lsp.log") '()))
(bug-wait 500)
(define rows (folds))
(define (sane? row)
  (and (>= (vector-ref row 0) 0)
       (>= (vector-ref row 1) (vector-ref row 0))
       (< (vector-ref row 1) 1000000)))
(check "fold rows are sane" #t (and (not (null? rows)) (map sane? rows)))
(display (string-append "FOLDS " (value->string rows) "\n"))
