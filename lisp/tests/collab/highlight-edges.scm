;;; J5: block comments, semicolons inside strings and vector literals get the
;;; right faces and do not bleed into each other.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "#| block ; comment |#\n(display \"a;b\")\n#(1 2)\n")
(%redisplay)

(check-face "block start" 1 1 "comment")
(check-face "block semicolon" 1 10 "comment")
(check-face "function" 2 2 "function")
(check-face "string start" 2 10 "string")
(check-face "string end" 2 13 "string")
(check-face "number one" 3 3 "number")
(check-face "number two" 3 5 "number")
