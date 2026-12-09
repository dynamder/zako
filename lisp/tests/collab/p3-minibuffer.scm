;;; P3: the minibuffer projection is observable: prompt/input, cursor and the
;;; chrome state used by state queries.

(set-buffer (find-buffer "*scratch*"))

(%set-minibuffer! #t "M-x " "sav")
(check-minibuffer "open prompt and input" "M-x sav")
(check-cursor "minibuffer cursor" 8 24)

(let ((state (%minibuffer-state)))
  (check "prompt" "M-x " (vector-ref state 0))
  (check "input" "sav" (vector-ref state 1)))

(%set-minibuffer! #f "" "")
(check-minibuffer "closed" "")
