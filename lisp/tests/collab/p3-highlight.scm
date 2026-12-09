;;; P3: syntax faces stay attached to the right cells after an edit.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "(define s \"hi\") ; c")
(%redisplay)

(check-line "text" 1 "(define s \"hi\") ; c")
(check-face "delimiter" 1 1 "delimiter")
(check-face "keyword" 1 2 "keyword")
(check-face "string" 1 11 "string")
(check-face "comment" 1 17 "comment")
