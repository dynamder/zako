;;; Save-answer routing and the discard confirmation prompt.

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "scratch")

(check "save answer" 'save (quit-answer-action "y"))
(check "yes answer" 'save (quit-answer-action "yes"))
(check "uppercase save answer" 'save (quit-answer-action "Y"))
(check "discard answer" 'discard (quit-answer-action "n"))
(check "no answer" 'discard (quit-answer-action "no"))
(check "uppercase discard answer" 'discard (quit-answer-action "N"))
(check "empty answer cancels" 'cancel (quit-answer-action ""))
(check "any other answer cancels" 'cancel (quit-answer-action "maybe"))
(check "discard prompt lists modified buffers"
       "Discard 1 unsaved buffer (*scratch*)? (y/n) "
       (discard-buffers-prompt))
