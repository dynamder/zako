;;; M4: the kill ring keeps older kills, appends consecutive kills and lets
;;; M-y (yank-pop) cycle through them.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

;; An empty ring must complain instead of inserting an empty string.
(run-command 'yank)
(check-echo "empty ring" "Error: Kill ring is empty")

;; Fresh kills become separate entries; the newest is yanked first.
(kill-new "first")
(kill-new "second")
(check "ring newest first" (list "second" "first") (kill-ring))
(goto-char 0)
(yank)
(check-buffer "yank newest" "second")
(yank-pop)
(check-buffer "yank-pop older" "first")
(yank-pop)
(check-buffer "yank-pop wraps" "second")

;; Consecutive kill commands append, including the newline C-k kills at EOL.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abc\ndef")
(goto-char 1)
(run-command 'kill-line)
(run-command 'kill-line)
(run-command 'kill-line)
(check "consecutive kill appends" "bc\ndef" (kill-ring-ref 0))
(check-buffer "kill lines removed" "a")
(goto-char 1)
(yank)
(check-buffer "yank appended kill" "abc\ndef")

;; M-d kills forward through the next word and appends to an earlier M-d.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "alpha beta gamma")
(goto-char 0)
(run-command 'kill-word)
(run-command 'kill-word)
(check "kill-word appends" "alpha beta" (kill-ring-ref 0))
(check-buffer "kill-word removed" " gamma")
(goto-char 0)
(yank)
(check-buffer "yank killed words" "alpha beta gamma")

;; A leading run of whitespace is part of the forward word kill.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "  pad")
(goto-char 0)
;; Direct buffer setup does not touch command history; reset it explicitly.
(record-command! 'test-setup)
(run-command 'kill-word)
(check "kill-word takes whitespace" "  pad" (kill-ring-ref 0))
(check-buffer "kill-word took whitespace" "")

;; At the end of the buffer kill-word reports instead of killing.
(goto-char (point-max))
(run-command 'kill-word)
(check-echo "kill-word at end" "End of buffer")

;; Different kill commands start a new entry (deliberate, see docs/kill-ring.md §7).
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "one\ntwo")
(goto-char 0)
(run-command 'kill-line)
(run-command 'kill-word)
(check "different kill commands do not merge" "\ntwo" (kill-ring-ref 0))
(check "previous kill keeps its own entry" "one" (kill-ring-ref 1))

;; A backward kill-region prepends to the previous kill.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abcdef")
(goto-char 0)
(%set-buffer-mark! (current-buffer) 3)
(run-command 'kill-region)
(goto-char 0)
(%set-buffer-mark! (current-buffer) 2)
(run-command 'kill-region)
(check "backward kill prepends" "deabc" (kill-ring-ref 0))
(check-buffer "backward kill removed" "f")

;; M-w starts a new entry instead of appending to the previous kill.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "hello")
(goto-char 0)
(%set-buffer-mark! (current-buffer) 5)
(run-command 'copy-region)
(check "copy starts new entry" "hello" (kill-ring-ref 0))
(let ((length-before (length (kill-ring))))
  (run-command 'copy-region)
  (check "copy dedupes the head" length-before (length (kill-ring))))

;; The ring is capped and drops the oldest entries.
(set-kill-ring-max! 3)
(kill-new "k1")
(kill-new "k2")
(kill-new "k3")
(kill-new "k4")
(check "ring cap" (list "k4" "k3" "k2") (kill-ring))
(set-kill-ring-max! 60)

;; Editing after a yank invalidates yank-pop.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(kill-new "alpha")
(kill-new "beta")
(goto-char 0)
(yank)
(insert "!")
(run-command 'yank-pop)
(check-echo "stale yank-pop" "Error: Previous command was not a yank")

;; yank and yank-pop share one undo group.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(kill-new "one")
(kill-new "two")
(goto-char 0)
(run-command 'yank)
(run-command 'yank-pop)
(check-buffer "yank-pop replaces text" "one")
(undo)
(check-buffer "one undo clears the yank cycle" "")

;; The ring is global, so another buffer sees the same kills.
(kill-new "shared")
(let ((other (get-buffer-create "*kill-other*")))
  (set-buffer other)
  (delete-region 0 (point-max))
  (yank)
  (check-buffer "ring shared across buffers" "shared")
  (kill-buffer-object other))
(set-buffer (find-buffer "*scratch*"))
(check "ring survives buffer switch" "shared" (kill-ring-ref 0))

;; The M-y binding reaches yank-pop through the normal key dispatcher.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(kill-new "old")
(kill-new "new")
(goto-char 0)
(handle-key "C-y")
(handle-key "M-y")
(check-buffer "M-y key binding" "old")

;; M-d is bound through the same dispatcher.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "one two")
(goto-char 0)
(handle-key "M-d")
(check-buffer "M-d key binding" " two")
(check "M-d ring entry" "one" (kill-ring-ref 0))
