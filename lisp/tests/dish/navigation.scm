;;; Opening files and subdirectories, refreshing, going up and quitting.

(define root (test-dir "dish-nav"))
(delete-path root #t)
(make-directory root)
(test-write (string-append root "file.txt") "file text\n")
(make-directory (string-append root "sub"))
(test-write (string-append root "sub/inner.txt") "inner\n")

(define (goto-entry name)
  (let loop ((entries (dish-entries)) (index 0))
    (cond
      ((null? entries) (error (string-append "entry not found: " name)))
      ((string=? (dish-entry-name (car entries)) name)
       (goto-char (car (line-bounds (+ 3 index)))))
      (else (loop (cdr entries) (+ index 1))))))

(set-buffer (find-buffer "*scratch*"))
(define parent (dish-open root))
(define dish-dir (dish-directory))

(goto-entry "file.txt")
(dish-open-entry)
(check-echo "open file echo" "Opened file.txt")
(check "open file mode" "Text" (%buffer-mode-name (current-buffer)))
(check-line "open file text" 1 "file text")

(set-buffer parent)
(test-write (string-append root "late.txt") "late")
(dish-refresh)
(check-echo "refresh echo" (string-append "Refreshed " (dish-directory)))
(check "refresh sees new entry" #t
       (any (lambda (entry) (string=? (dish-entry-name entry) "late.txt"))
            (dish-entries)))

(goto-entry "sub")
(dish-open-entry)
(check "open subdirectory mode" 'dish-mode (major-mode))
(check "open subdirectory name" "sub" (basename (dish-directory)))
(check-line "sub summary" 2 "  1 entries  |  Sort: name  |  Marks: 0")
(check "subdirectory entry" #t (string-suffix? "inner.txt" (buffer-line 3)))
(define child (current-buffer))
(define child-dir (dish-directory))
(dish-up-directory)
(check "up returns to parent" parent (current-buffer))
(set-buffer child)
(dish-quit)
(check "quit returns to parent" parent (current-buffer))
(check "quit kills child buffer" #f (find-buffer child-dir))
(check-echo "quit echo" "Quit")

(dish-quit)
(check "quit parent returns to scratch" "*scratch*"
       (buffer-name (current-buffer)))
(check "dish buffer killed" #f (find-buffer dish-dir))

(delete-path root #t)
