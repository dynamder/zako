;;; IGNORED: run by crates/zako/tests/issues_encoding.rs, which sets ZAKO_ISSUE_36_PATH.
;;; Regression for #36: Files with long paths open but cannot be saved

(test-start "long-path-save")

(set-buffer (visit-file (%getenv "ZAKO_ISSUE_36_PATH")))
(check-buffer "the long-path file opens" "before")
(goto-char (point-max))
(insert "!")
(save-current-buffer)
(check "modified cleared after save" #f (buffer-modified? (current-buffer)))
