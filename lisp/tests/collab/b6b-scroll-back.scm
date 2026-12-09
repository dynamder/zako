;;; B6: coming back left resets the view to the line start, not a mid-glyph offset.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(goto-char 0)
(insert-file-contents "lisp/tests/fixtures/long-cjk-sep.txt")
(goto-char 0)
(end-of-line)
(forward-word)
(%redisplay)
(check-point "next long line" 2 5)
(check-frame-row "line 1" 1 "你好世界, 你好世界, 你好世界, 你好世界, 你好世界, 你好世界, 你好世界, 你好世界, ")
(check-frame-row "line 2" 2 "你好世界, 你好世界, 你好世界, 你好世界, 你好世界, 你好世界, 你好世界, 你好世界, ")
