;;; dish.scm --- show the current directory in a Dish buffer.
;;;
;;; Run: target/debug/zako.exe --batch lisp/demo/dish.scm --dump-frame=text
;;; In the TUI: press C-x d and accept the current directory, or run M-x dish.

(let ((buffer (dish-open ".")))
  (%session-focus-buffer! buffer))
