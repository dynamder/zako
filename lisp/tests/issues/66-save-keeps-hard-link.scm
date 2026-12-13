;;; IGNORED: run by crates/zako/tests/issues_encoding.rs, which writes the fixtures.
;;; Regression for #66: Saving breaks hard links (atomic replace)

(test-start "save-keeps-hard-link")

(set-buffer (visit-file "target/issues-files/66-hardlink-a.txt"))
(check-buffer "the linked file opens" "before\n")
(goto-char (point-max))
(insert "!")
(save-current-buffer)
(check "the edit is persisted" #f (buffer-modified? (current-buffer)))
