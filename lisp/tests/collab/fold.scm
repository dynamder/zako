;;; fold.scm --- source-preserving folds built from Replace spans.

(test-start "fold")
(define dir (test-dir "fold"))
(define file (string-append dir "folded.scm"))
(define source
  "(define (square x)\n  (* x x))\n\n(define (cube x)\n  (* x (square x)))\n")

(let ((buffer (get-buffer-create "folded.scm")))
  (set-buffer buffer)
  (delete-region 0 (point-max))
  (insert source)
  (scm-mode)
  (set-buffer-file-name! buffer file)
  (%set-buffer-modified! buffer #f)
  (check "fold key" 'fold-toggle (lookup-key-exact "C-c C-f"))
  (goto-char 21)
  (fold-toggle)
  (check "folded display"
         "…\n\n(define (cube x)\n  (* x (square x)))\n"
         (%buffer-text buffer))
  (check "folded source kept" source (%source-text buffer))
  (check "folded is not modified" #f (%buffer-modified? buffer))
  (check "real search skips hidden text" #f (search-forward "define (square"))

  (%set-buffer-modified! buffer #t)
  (save-current-buffer)
  (check "save writes hidden source" source (file-text file))

  (fold-toggle)
  (check "unfold restores display" source (%buffer-text buffer))
  (check "unfold keeps source" source (%source-text buffer))

  (fold-toggle)
  (search-forward "cube")
  (fold-toggle)
  (check "two folds collapse both forms" "…\n\n…\n" (%buffer-text buffer))
  (fold-open-all)
  (check "open all restores the buffer" source (%buffer-text buffer)))
