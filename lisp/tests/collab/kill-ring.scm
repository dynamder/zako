;;; M4: the kill ring chains consecutive kills, cycles with M-y and supports
;;; M-d. Command history is driven through `run-command`/`handle-key`; direct
;;; buffer setup does not touch it, so independent cases reset it explicitly.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

;; An empty ring must complain instead of inserting an empty string.
(run-command 'yank)
(check-echo "empty ring" "Error: Kill ring is empty")

;; Fresh kills stack newest first; yank/yank-pop cycle and wrap.
(kill-new "first")
(kill-new "second")
(check "ring newest first" (list "second" "first") (kill-ring))
(goto-char 0)
(yank)
(check-buffer "yank newest" "second")
(check "yank sets mark" 0 (mark))
(yank-pop)
(check-buffer "yank-pop older" "first")
(yank-pop)
(check-buffer "yank-pop wraps" "second")

;; Consecutive C-k appends, including the newline C-k kills at EOL.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abc\ndef")
(goto-char 1)
(record-command! 'test-setup)
(run-command 'kill-line)
(run-command 'kill-line)
(run-command 'kill-line)
(check "consecutive C-k appends" "bc\ndef" (kill-ring-ref 0))
(check-buffer "kill lines removed" "a")
(goto-char 1)
(yank)
(check-buffer "yank appended kill" "abc\ndef")

;; A different kill command continues the chain: Emacs normalizes this-command
;; to kill-region after every kill.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "one\ntwo")
(goto-char 0)
(record-command! 'test-setup)
(run-command 'kill-line)
(run-command 'kill-word)
(check "C-k then M-d appends" "one\ntwo" (kill-ring-ref 0))
(check-buffer "C-k then M-d removed" "")

;; Consecutive M-d kills append whole words.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "alpha beta gamma")
(goto-char 0)
(record-command! 'test-setup)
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
(record-command! 'test-setup)
(run-command 'kill-word)
(check "kill-word takes whitespace" "  pad" (kill-ring-ref 0))
(check-buffer "kill-word took whitespace" "")

;; At the end of the buffer kill-word reports; empty text never enters the ring.
(goto-char (point-max))
(run-command 'kill-word)
(check-echo "kill-word at end" "End of buffer")

;; M-Backspace kills back to the word start and prepends to the ring.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "alpha beta")
(goto-char (point-max))
(record-command! 'test-setup)
(run-command 'backward-kill-word)
(run-command 'backward-kill-word)
(check "backward-kill-word prepends" "alpha beta" (kill-ring-ref 0))
(check-buffer "backward-kill-word removed both" "")
(goto-char 0)
(yank)
(check-buffer "yank backward killed words" "alpha beta")

;; A backward kill after a forward kill still chains, prepending.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "one two")
(goto-char 3)
(record-command! 'test-setup)
(run-command 'kill-word)
(run-command 'backward-kill-word)
(check "M-d then M-Backspace chains" "one two" (kill-ring-ref 0))
(check-buffer "M-d then M-Backspace removed" "")

;; At the start of the buffer backward-kill-word reports.
(goto-char 0)
(run-command 'backward-kill-word)
(check-echo "backward-kill-word at start" "Beginning of buffer")

;; C-M-w lets the next kill append even after a non-kill command.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "alpha beta")
(goto-char 0)
(record-command! 'test-setup)
(run-command 'kill-word)
(run-command 'forward-word)
(run-command 'move-beginning-of-buffer)
(run-command 'append-next-kill)
(check-echo "append-next-kill message"
            "If the next command is a kill, it will append")
(run-command 'kill-word)
(check "C-M-w appends next kill" "alpha beta" (kill-ring-ref 0))
(check-buffer "C-M-w removed rest" "")

;; If the next command is not a kill, C-M-w has no effect.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "alpha beta")
(goto-char 0)
(record-command! 'test-setup)
(run-command 'kill-word)
(run-command 'set-mark-command)
(run-command 'append-next-kill)
(run-command 'set-mark-command)
(run-command 'kill-word)
(check "C-M-w ignored by non-kill" " beta" (kill-ring-ref 0))
(check "kill before C-M-w stays separate" "alpha" (kill-ring-ref 1))

;; A backward kill-region prepends to the previous kill.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abcdef")
(goto-char 0)
(%set-buffer-mark! (current-buffer) 3)
(record-command! 'test-setup)
(run-command 'kill-region)
(goto-char 0)
(%set-buffer-mark! (current-buffer) 2)
(run-command 'kill-region)
(check "backward kill prepends" "deabc" (kill-ring-ref 0))
(check-buffer "backward kill removed" "f")

;; M-w appends when the previous command was a kill, but does not extend the
;; chain itself, so a second M-w starts a new entry (Emacs copy-region-as-kill).
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "hello")
(goto-char 0)
(%set-buffer-mark! (current-buffer) 5)
(record-command! 'test-setup)
(run-command 'kill-region)
(insert "world")
(goto-char 5)
(%set-buffer-mark! (current-buffer) 0)
(run-command 'copy-region)
(check "M-w appends after a kill" "helloworld" (kill-ring-ref 0))
(check-buffer "M-w keeps text" "world")
(goto-char 5)
(%set-buffer-mark! (current-buffer) 0)
(run-command 'copy-region)
(check "second M-w starts a new entry" "world" (kill-ring-ref 0))
(check "first M-w entry remains" "helloworld" (kill-ring-ref 1))

;; Duplicates stay in the ring by default, like `kill-do-not-save-duplicates'
;; being nil in Emacs.
(kill-new "dup")
(kill-new "dup")
(check "duplicates kept" "dup" (kill-ring-ref 0))
(check "duplicates kept twice" "dup" (kill-ring-ref 1))
(set-kill-do-not-save-duplicates! #t)
(let ((length-before (length (kill-ring))))
  (kill-new "dup")
  (check "duplicates option skips head" length-before (length (kill-ring))))
(set-kill-do-not-save-duplicates! #f)

;; The ring is capped and drops the oldest entries.
(set-kill-ring-max! 3)
(kill-new "k1")
(kill-new "k2")
(kill-new "k3")
(kill-new "k4")
(check "ring cap" (list "k4" "k3" "k2") (kill-ring))
(set-kill-ring-max! 120)

;; C-k with only blanks after point kills through the newline.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abc   \ndef")
(goto-char 3)
(record-command! 'test-setup)
(run-command 'kill-line)
(check "kill-line blanks take newline" "   \n" (kill-ring-ref 0))
(check-buffer "kill-line blanks result" "abcdef")

;; At the end of the buffer kill-line reports instead of killing.
(goto-char (point-max))
(run-command 'kill-line)
(check-echo "kill-line at end" "End of buffer")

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
(record-command! 'test-setup)
(handle-key "M-d")
(check-buffer "M-d key binding" " two")
(check "M-d ring entry" "one" (kill-ring-ref 0))

;; M-Backspace is bound through the same dispatcher.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "one two")
(goto-char (point-max))
(record-command! 'test-setup)
(handle-key "M-Backspace")
(check-buffer "M-Backspace key binding" "one ")
(check "M-Backspace ring entry" "two" (kill-ring-ref 0))

;; C-M-w is bound through the same dispatcher.
(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "alpha beta")
(goto-char 0)
(record-command! 'test-setup)
(handle-key "M-d")
(handle-key "C-f")
(handle-key "C-M-w")
(check-echo "C-M-w key binding"
            "If the next command is a kill, it will append")
(handle-key "M-d")
(check "C-M-w key binding appends" "alphabeta" (kill-ring-ref 0))
