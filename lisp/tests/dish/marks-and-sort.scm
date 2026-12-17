;;; Marking, deletion flags, toggling, kill filename and sorting.

(define root (test-dir "dish-marks"))
(delete-path root #t)
(make-directory root)
(test-write (string-append root "a.txt") "a")
(test-write (string-append root "b.txt") "bbbb")
(test-write (string-append root "c.txt") "cc")

(define (goto-line line)
  (goto-char (car (line-bounds (- line 1)))))

(set-buffer (find-buffer "*scratch*"))
(define dish (dish-open root))

(dish-mark)
(check "mark a.txt" "*" (alist-get "a.txt" (dish-marks) #f))
(check-point "mark moves down" 5 1)
(dish-flag-delete)
(check "flag b.txt" "D" (alist-get "b.txt" (dish-marks) #f))
(check-point "flag moves down" 6 1)
(dish-unmark)
(check "unmark c.txt" #f (alist-get "c.txt" (dish-marks) #f))
(dish-unmark-backward)
(check "unmark backward clears b.txt" #f (alist-get "b.txt" (dish-marks) #f))
(check-point "unmark backward moves up" 5 1)
(dish-unmark-all)
(check "unmark all" '() (dish-marks))
(check "summary marks cleared" "  3 entries  |  Sort: name  |  Marks: 0"
       (buffer-line 1))

(dish-toggle-marks)
(check "toggle marks all" 3 (length (dish-marks)))
(check "toggle marker star" "*" (alist-get "a.txt" (dish-marks) #f))
(dish-toggle-marks)
(check "toggle again clears" '() (dish-marks))

(goto-line 4)
(dish-copy-filename-as-kill)
(check-echo "kill filename echo" "Killed a.txt")
(check "kill ring filename" "a.txt" (car (kill-ring)))

(dish-sort-cycle)
(check-echo "sort cycle to time" "Sort: time")
(check "sort state time" 'time (dish-sort))
(dish-sort-cycle)
(check "sort state size" 'size (dish-sort))
(dish-sort-cycle)
(check "sort state name" 'name (dish-sort))
(check-line "summary sort name" 2 "  3 entries  |  Sort: name  |  Marks: 0")

(set-buffer (find-buffer "*scratch*"))
(kill-buffer-object dish)
(delete-path root #t)
