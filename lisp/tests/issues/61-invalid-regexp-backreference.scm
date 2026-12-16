;;; Regression for #61: a backreference past the last capturing group is an
;;; invalid replacement, not an empty string.

(test-start "invalid-regexp-backreference")

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abc abc")
(goto-char 0)
(check "out-of-range backreference is rejected"
       "Invalid replacement: no capture group 9"
       (with-handler (lambda (error) (value->string error))
                     (query-replace-all 'regexp "a" "\\9")))
(check-buffer "rejected replacement leaves the buffer unchanged" "abc abc")
(check "backreference without groups names group 1"
       "Invalid replacement: no capture group 1"
       (with-handler (lambda (error) (value->string error))
                     (query-replace-all 'regexp "a" "\\1")))
(check-buffer "rejected group 1 leaves the buffer unchanged" "abc abc")

(delete-region 0 (point-max))
(insert "foobar")
(goto-char 0)
(check "context-sensitive groups keep the full region"
       (vector "foo" "foo")
       (%buffer-regexp-groups (current-buffer) 0 3 "(foo)\\B" #t))
(check "context-sensitive replacement count" 1
       (query-replace-all 'regexp "(foo)\\B" "X\\1"))
(check-buffer "context-sensitive replacement text" "Xfoobar")

(delete-region 0 (point-max))
(insert "a")
(goto-char 0)
(check "absent optional group expands empty" 1
       (query-replace-all 'regexp "(a)(b)?" "\\1[\\2]"))
(check-buffer "absent optional group result" "a[]")

(let ((buffer (get-buffer-create "issue-61-virtual")))
  (set-buffer buffer)
  (insert "abcdef")
  (set-buffer-read-only! buffer #t)
  (let ((id (virtual-replace buffer 1 3 "ab a" "fold" #t #t)))
    (check "virtual replacement display" "aab adef" (buffer-text buffer))
    (goto-char 1)
    (set-point-region! buffer 1 id)
    (check "virtual groups convert the display offset"
           (vector "ab" "a" "b")
           (%buffer-regexp-groups buffer 1 3 "(a)(b)?" #t))
    (check "virtual groups reject a start before the span"
           "edit does not belong to the requested region"
           (with-handler (lambda (error) (value->string error))
                         (%buffer-regexp-groups buffer 0 3 "(a)(b)?" #t)))
    (check "virtual groups reject an end after the span"
           "edit does not belong to the requested region"
           (with-handler (lambda (error) (value->string error))
                         (%buffer-regexp-groups buffer 1 6 "(a)(b)?" #t)))
    (check "virtual regexp replacement with whole match and optional group"
           2
           (query-replace-all 'regexp "(a)(b)?" "\\&[\\1,\\2]"))
    (check-buffer "virtual regexp replacement display"
                  "aab[a,b] a[a,]def")
    (check "virtual regexp replacement keeps the source"
           "abcdef"
           (source-text buffer))
    (check "virtual missing group reports the exact error"
           "Invalid replacement: no capture group 9"
           (with-handler (lambda (error) (value->string error))
                         (query-replace-all 'regexp "(a)(b)?" "\\9")))
    (check-buffer "virtual failed replacement keeps the display"
                  "aab[a,b] a[a,]def"))
  (kill-buffer-object buffer))

(check "regexp groups reject a negative buffer id"
       "no such buffer: -1"
       (with-handler (lambda (error) (value->string error))
                     (%buffer-regexp-groups -1 0 1 "a" #t)))
