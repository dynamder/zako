;;; Save-answer routing and the discard confirmation prompt.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "scratch")

(check "save answer" 'save (quit-answer-action "y"))
(check "discard answer" 'discard (quit-answer-action "n"))
(check "empty answer cancels" 'cancel (quit-answer-action ""))
(check "any other answer cancels" 'cancel (quit-answer-action "maybe"))
(check "discard prompt lists modified buffers"
       "Discard 1 unsaved buffer (*scratch*)? (yes/no) "
       (discard-buffers-prompt))
