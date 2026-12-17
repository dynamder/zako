;;; Creating, renaming, copying and deleting entries from a Dish buffer.

(define root (test-dir "dish-ops"))
(delete-path root #t)
(make-directory root)
(test-write (string-append root "a.txt") "hello")
(test-write (string-append root "b.txt") "bb")
(make-directory (string-append root "sub"))
(test-write (string-append root "sub/inner.txt") "inner")

(define (goto-entry name)
  (let loop ((entries (dish-entries)) (index 0))
    (cond
      ((null? entries) (error (string-append "entry not found: " name)))
      ((string=? (dish-entry-name (car entries)) name)
       (goto-char (car (line-bounds (+ 3 index)))))
      (else (loop (cdr entries) (+ index 1))))))

(define (capture-error thunk)
  (with-handler (lambda (error) (value->string error)) (thunk) #f))

(set-buffer (find-buffer "*scratch*"))
(define dish (dish-open root))

(dish-create-directory "newdir")
(check "create directory" #t (file-directory? (path-join (dish-directory) "newdir")))
(check-echo-prefix "create message" "Created directory ")
(check "create moves to new entry" "newdir" (dish-entry-name (dish-current-entry)))

(dish-rename-entry "a.txt" "renamed.txt")
(check-echo-prefix "rename message" "Renamed a.txt")
(check "rename removes old" #f (file-exists? (path-join (dish-directory) "a.txt")))
(check "rename writes target" "hello"
       (file-text (path-join (dish-directory) "renamed.txt")))

(dish-copy-entry "renamed.txt" "copy.txt")
(check "copy file" "hello" (file-text (path-join (dish-directory) "copy.txt")))
(dish-copy-entry "renamed.txt" "sub")
(check "copy into directory" #t
       (file-exists? (path-join (dish-directory) "sub/renamed.txt")))

(check "copy onto existing errors" #t
       (string-prefix? "Destination exists"
                       (capture-error
                         (lambda () (dish-copy-entry "renamed.txt" "copy.txt")))))
(check "rename onto existing errors" #t
       (string-prefix? "Destination exists"
                       (capture-error
                         (lambda () (dish-rename-entry "renamed.txt" "copy.txt")))))
(check "create existing errors" #t
       (string-prefix? "Already exists"
                       (capture-error
                         (lambda () (dish-create-directory "newdir")))))

(goto-entry "renamed.txt")
(dish-mark)
(goto-entry "b.txt")
(dish-flag-delete)
(dish-delete-flagged #f)
(check-echo "delete flagged message" "Deleted 1 entries")
(check "flagged file removed" #f (file-exists? (path-join (dish-directory) "b.txt")))
(check "marked file kept" #t
       (file-exists? (path-join (dish-directory) "renamed.txt")))
(check "flag cleared after delete" #f (alist-get "b.txt" (dish-marks) #f))
(check "ordinary mark kept" "*" (alist-get "renamed.txt" (dish-marks) #f))

(check "non-recursive directory delete errors" #t
       (string-prefix? "Dish:" (capture-error
                                 (lambda () (dish-delete-entry "sub" #f)))))
(check "non-recursive keeps directory" #t
       (file-directory? (path-join (dish-directory) "sub")))
(dish-delete-entry "sub" #t)
(check "recursive removes directory" #f
       (file-exists? (path-join (dish-directory) "sub")))

(set-buffer (find-buffer "*scratch*"))
(kill-buffer-object dish)
(delete-path root #t)
