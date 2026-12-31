;;; Marked files drive batch copy, rename and delete operations.

(define root (test-dir "dish-marked-ops"))
(delete-path root #t)
(make-directory root)
(test-write (string-append root "a.txt") "aa")
(test-write (string-append root "b.txt") "bb")
(test-write (string-append root "e.txt") "ee")
(test-write (string-append root "f.txt") "ff")
(make-directory (string-append root "copy-target"))
(make-directory (string-append root "move-target"))

(define (goto-entry name)
  (let loop ((entries (dish-entries)) (index 0))
    (cond
      ((null? entries) (error (string-append "entry not found: " name)))
      ((string=? (dish-entry-name (car entries)) name)
       (goto-char (car (line-bounds (+ 3 index)))))
      (else (loop (cdr entries) (+ index 1))))))

(set-buffer (find-buffer "*scratch*"))
(define dish (dish-open root))

(goto-entry "a.txt")
(dish-mark)
(goto-entry "b.txt")
(dish-mark)
(dish-copy-marked "copy-target")
(check-echo "copy marked message" "Copied 2 entries")
(check "copy marked a" "aa"
       (file-text (path-join (dish-directory) "copy-target/a.txt")))
(check "copy marked b" "bb"
       (file-text (path-join (dish-directory) "copy-target/b.txt")))

(dish-rename-marked "move-target")
(check-echo "rename marked message" "Renamed 2 entries")
(check "renamed source gone" #f
       (file-exists? (path-join (dish-directory) "a.txt")))
(check "renamed target exists" "aa"
       (file-text (path-join (dish-directory) "move-target/a.txt")))
(check "renamed marks pruned" '() (dish-marks))

(goto-entry "e.txt")
(dish-mark)
(goto-entry "f.txt")
(dish-mark)
(dish-delete-marked #f)
(check-echo "delete marked message" "Deleted 2 entries")
(check "deleted e" #f (file-exists? (path-join (dish-directory) "e.txt")))
(check "deleted f" #f (file-exists? (path-join (dish-directory) "f.txt")))

(set-buffer (find-buffer "*scratch*"))
(kill-buffer-object dish)
(delete-path root #t)
