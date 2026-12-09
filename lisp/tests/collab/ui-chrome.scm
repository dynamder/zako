;;; Minibuffer and echo are first-class screen rows: their base faces and prompt
;;; run must be visible to face and frame checks.

(%set-minibuffer! #t "M-x " "un")
(check-minibuffer "open" "M-x un")
(check-face "prompt face" 24 1 "minibuffer-prompt")
(check-face "input face" 24 5 "minibuffer")
(%set-minibuffer! #f "" "")

(error-message "boom")
(check-echo "boom" "boom")
(check-face "error face" 24 1 "echo-error")
