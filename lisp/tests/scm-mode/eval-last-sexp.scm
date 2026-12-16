;;; C-x C-e evaluates the sexp before point and echoes the value.

(test-start "eval-last-sexp")

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))

(insert "(+ 1 2)")
(eval-last-sexp)
(check-echo "eval value" "=> 3")
(check-buffer "buffer unchanged" "(+ 1 2)")
