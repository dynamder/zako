;;; BUG: the eval path cannot evaluate a quoted improper list; a dotted pair
;;; read from a string must survive `eval`.

(test-start "26-eval-dotted-pair")
(define alist (eval (read (open-input-string "(quote ((\"a\" . \"b\")))"))))
(check "alist eval" "a" (car (car alist)))
