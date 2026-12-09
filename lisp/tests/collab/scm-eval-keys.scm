;;; I11: C-M-x, C-c C-r and C-c C-b evaluate the defun, region and buffer.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "(+ 40 2)")
(goto-char 0)

(press "C-M-x")
(check-echo "eval defun" "=> 42")

(delete-region 0 (point-max))
(insert "(define scm-a 1)\n(define scm-b 2)")
(goto-char 0)
(press "C-@")
(press "M->")
(press "C-c C-r")
(check-echo "eval region" "Evaluated 2 form(s)")
(if (and (= (eval 'scm-a) 1) (= (eval 'scm-b) 2))
    #t
    (error "region values missing"))

(delete-region 0 (point-max))
(insert "(define scm-c 3)\n(define scm-d 4)")
(press "C-c C-b")
(check-echo "eval buffer" "Evaluated 2 form(s)")
(check "buffer values" (list 3 4) (list (eval 'scm-c) (eval 'scm-d)))
