;;; E1: opening a file shows its text and auto-detected mode.

(set-buffer (find-buffer "*scratch*"))
(find-file "lisp/tests/fixtures/cjk.txt")

(check-echo "opened message" "Opened cjk.txt")
(check-line "opened text" 1 "你好世界")
(check "opened mode" "Text" (%buffer-mode-name (current-buffer)))
