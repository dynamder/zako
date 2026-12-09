;;; J1: syntax highlighting is visible as named faces.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "(define x 1) ; note")
(%redisplay)

(check-line "text" 1 "(define x 1) ; note")
(check-face "delimiter" 1 1 "delimiter")
(check-face "keyword" 1 2 "keyword")
(check-face "number" 1 11 "number")
(check-face "comment" 1 14 "comment")
