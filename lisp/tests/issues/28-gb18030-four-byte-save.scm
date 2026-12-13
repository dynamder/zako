;;; IGNORED: run by crates/zako/tests/issues_encoding.rs, which writes the fixtures.
;;; Regression for #28: GB18030 files with four-byte characters open but can never be saved

(test-start "gb18030-four-byte-save")

(set-buffer (visit-file "target/issues-files/28-gb18030.txt"))
(check "the four-byte character opens"
       #t
       (string-contains? (buffer-text (current-buffer)) "😀"))
(check "saving the unmodified fixture succeeds"
       #t
       (with-handler (lambda (error) (value->string error))
                     (begin
                       (save-current-buffer)
                       #t)))
