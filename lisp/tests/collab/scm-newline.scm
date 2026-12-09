;;; I3: Enter auto-indents only in code context; C-j always indents; a closing
;;; delimiter after point stays at the end of the new line; Tab uses the mode
;;; indent function.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(insert "(define (f)")
(goto-char (point-max))
(newline-and-indent)
(check-buffer "indent after enter" "(define (f)\n  ")

(delete-region 0 (point-max))
(insert "(display \"one")
(goto-char (point-max))
(newline-and-indent)
(check-buffer "no indent in string" "(display \"one\n")

(delete-region 0 (point-max))
(insert "; note")
(goto-char (point-max))
(newline-and-indent)
(check-buffer "no indent in comment" "; note\n")

(delete-region 0 (point-max))
(insert "(define (f)")
(goto-char (point-max))
(newline-and-indent)
(check-buffer "c-j always indents" "(define (f)\n  ")

(delete-region 0 (point-max))
(insert "(define (f))")
(goto-char 11)
(newline-and-indent)
(check-buffer "closing delimiter stays" "(define (f)\n  )")

(delete-region 0 (point-max))
(insert "(let ((a 1)\n)\n")
(goto-char (car (line-bounds 1)))
(indent-for-tab-command)
(check-buffer "tab indents line" "(let ((a 1)\n     )\n")

(delete-region 0 (point-max))
(insert "#| note")
(goto-char (point-max))
(newline-and-indent)
(check-buffer "no indent in block comment" "#| note\n")

(delete-region 0 (point-max))
(insert "#| a\nb |#")
(goto-char (car (line-bounds 1)))
(indent-for-tab-command)
(check-buffer "block comment line unchanged" "#| a\nb |#")

(delete-region 0 (point-max))
(insert "(display \"one")
(goto-char (point-max))
(newline-and-indent)
(check-buffer "c-j in string" "(display \"one\n")

(delete-region 0 (point-max))
(insert "(display \"one")
(goto-char (point-max))
(indent-for-tab-command)
(check-buffer "tab in string" "(display \"one")
