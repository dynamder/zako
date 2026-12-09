;;; I6: C-M-a/e move to the defun edges; C-M-h marks it and C-w kills it.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "(define (f x)\n  (+ x 1))")
(goto-char 20)

(beginning-of-defun)
(check-point "defun start" 1 1)

(end-of-defun)
(check-point "defun end" 2 11)

(mark-defun)
(check-point "mark defun keeps point" 2 11)
(check-echo "mark set" "Mark set")

(kill-region)
(check-buffer "defun killed" "")
(check-echo "killed region" "Killed region")
