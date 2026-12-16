;;; Regression for #69: key kind is ignored, so Release events insert characters

(test-start "key-kind-ignored")

(let ((buffer (get-buffer-create "issue-69-keys")))
  (set-buffer buffer)
  (insert "ab")
  (goto-char 1)
  (handle-event (vector "key" "x" "release"))
  (check "a release event does not edit the buffer" "ab" (buffer-text buffer))
  (handle-event (vector "key" "y" "press"))
  (check "a press event inserts its character" "ayb" (buffer-text buffer))
  (handle-event (vector "key" "z" "repeat"))
  (check "a repeat event inserts its character" "ayzb" (buffer-text buffer))
  (check "press triggers the keymap" #t
         (key-triggers-command? (vector "key" "x" "press")))
  (check "repeat triggers the keymap" #t
         (key-triggers-command? (vector "key" "x" "repeat")))
  (check "release does not trigger the keymap" #f
         (key-triggers-command? (vector "key" "x" "release")))
  (kill-buffer-object buffer))
