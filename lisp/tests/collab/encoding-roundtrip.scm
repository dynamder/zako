;;; E3/E4/E5: reopening and saving a file keeps its encoding and line endings.
;;;
;;; The Rust test writes the fixtures first, then runs this script and checks
;;; the bytes on disk.

(define (append-exclamation path)
  (set-buffer (visit-file path))
  (end-of-line)
  (insert "!")
  (save-current-buffer)
  (check "saved" #f (buffer-modified? (current-buffer))))

(for-each (lambda (path)
            (if (file-exists? path) (append-exclamation path) #t))
          (list "target/encoding-crlf.txt"
                "target/encoding-gbk.txt"
                "target/encoding-utf16.txt"))
