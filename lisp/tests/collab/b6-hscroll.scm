;;; B6: after M-f reaches the next long line, the view must not cut a wide glyph.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(goto-char 0)
(insert-file-contents "lisp/tests/fixtures/long-cjk.txt")
(goto-char 0)
(end-of-line)
(forward-word)
(%redisplay)
(check-point "next long line" 2 161)
(check-frame-row "line 1" 1 "你好世界你好世界你好世界你好世界你好世界你好世界你好世界你好世界你好世界你好世界")
(check-frame-row "line 2" 2 "你好世界你好世界你好世界你好世界你好世界你好世界你好世界你好世界你好世界你好世界")
