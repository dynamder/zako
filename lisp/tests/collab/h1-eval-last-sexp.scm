;;; H1: C-x C-e evaluates the sexp before point and echoes the value.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(type "(+ 1 2)")
(press "C-x C-e")
(check-echo "eval value" "=> 3")
(check-buffer "buffer unchanged" "(+ 1 2)")
