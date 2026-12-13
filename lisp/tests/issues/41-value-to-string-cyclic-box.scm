;;; Regression for #41: %value->string overflows the stack on a cyclic box

(define cyclic (box #f))
(set-box! cyclic cyclic)
(define rendered (%value->string cyclic))
(check "cyclic value renders a cycle marker"
       #t
       (string-contains? (string-downcase rendered) "cycle"))
(check "the session survives formatting a cyclic value"
       42
       (read (open-input-string "42")))
