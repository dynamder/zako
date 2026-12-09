;;; J3: paging a highlighted file keeps text and faces aligned.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert-file-contents "lisp/tests/fixtures/forms-100.scm")
(goto-char 0)
(press "C-v")
(%redisplay)
(check-face "keyword after page" 1 2 "keyword")
