;;; dish.scm --- render a Dish listing with a mark and a sort applied.
;;;
;;; Run: target/debug/zako.exe --batch lisp/demo/dish.scm --dump-frame=text
;;; In the TUI: press C-x d and accept the current directory, or run M-x dish.

(let ((buffer (dish-open ".")))
  (if (not (null? (dish-entries)))
      (begin
        (goto-char (car (line-bounds 3)))
        (dish-mark)
        (dish-sort-cycle)
        (message "Dish demo: first entry marked, sorted by time"))
      #f)
  (%session-focus-buffer! buffer)
  (refresh-modelines))
