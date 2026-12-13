;;; IGNORED: run by crates/zako/tests/issues_encoding.rs, which writes the fixtures.
;;; Regression for #40: CR-only files gain LF line endings when edited and saved

(test-start "cr-only-edit-keeps-cr")

(set-buffer (visit-file "target/issues-files/40-cr-only.txt"))
(check "the bare CR survives visiting"
       #t
       (string-contains? (buffer-text (current-buffer)) "\r"))
(goto-char (point-max))
(newline)
(save-current-buffer)
(check "the edit is persisted" #f (buffer-modified? (current-buffer)))
