;;; A quoted improper list survives `eval`.

(test-start "eval-dotted-pair")
(define alist (eval (read (open-input-string "(quote ((\"a\" . \"b\")))"))))
(check "alist eval" "a" (car (car alist)))
