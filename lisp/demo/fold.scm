;;; fold.scm --- open a small Scheme buffer with its first form folded.
;;;
;;; Run: target/debug/zako.exe --batch lisp/demo/fold.scm --dump-frame=ansi
;;; Press C-c C-f on the stand-in to unfold it.

(let ((buffer (%buffer-create "fold-demo.scm")))
  (set-buffer buffer)
  (%session-focus-buffer! buffer)
  (insert "(define (square x)\n  (* x x))\n\n(define (cube x)\n  (* x (square x)))\n")
  (scm-mode)
  (goto-char 21)
  (fold-toggle))
