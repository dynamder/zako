;;; IGNORED: run by crates/zako/tests/issues_encoding.rs, which writes the fixtures.
;;; Regression for #35: Saving an unmodified binary or mixed-EOL file rewrites its bytes

(test-start "unmodified-save-keeps-bytes")

(check "mixed line endings open as text"
       #t
       (with-handler (lambda (error) #f)
                     (begin
                       (visit-file "target/issues-files/35-mixed-eol.txt")
                       (string-contains? (buffer-text (current-buffer)) "a"))))

(define (open-and-try-save path)
  (with-handler
    (lambda (error) #f)
    (begin
      (visit-file path)
      (with-handler (lambda (error) #f)
                    (begin
                      (save-current-buffer)
                      #t)))))

(open-and-try-save "target/issues-files/35-mixed-eol.txt")
(open-and-try-save "target/issues-files/35-binary.bin")
