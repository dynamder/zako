;;; G6: an eval error lands in the echo area with its line number and the
;;; command loop keeps accepting input.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "(car 1)")
(eval-last-sexp)
(check-echo "eval error"
            "Eval error at line 1: car expected a list or pair, found: 1")

(insert "ok")
(check-line "input still works" 1 "(car 1)ok")
