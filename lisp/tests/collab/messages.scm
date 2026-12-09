;;; H2/H5/G2: define-command is immediately visible to the dispatcher, and
;;; view-messages shows the log in a normal buffer.

(set-buffer (find-buffer "*scratch*"))
(define-command hello "say hi" (message "hello command"))

(execute-extended-command "hello")
(check-echo "defined command runs" "hello command")

(view-messages)
(check "messages current buffer" "*messages*" (buffer-name (current-buffer)))
(check-line "message logged" 4 "hello command")
(check-echo "viewing messages" "Viewing *messages*")

(switch-to-buffer "*scratch*")
(check "back to scratch" "*scratch*" (buffer-name (current-buffer)))
