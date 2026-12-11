;;; Bare CR line endings survive visiting and saving.

(test-start "cr-only-encoding")
(define dir (test-dir "cr-only"))
(define file (string-append dir "mac.txt"))

;; Saving with eol "lf" writes the buffer text verbatim, so this fixture holds
;; the raw bytes a\rb\rc (no LF anywhere).
(define fixture (get-buffer-create " *bug16-fixture*"))
(set-buffer fixture)
(insert "a\rb\rc")
(%set-buffer-eol! fixture "lf")
(%buffer-save-as! fixture (expand-file-name file))
(kill-buffer-object fixture)

(set-buffer (visit-file file))
(check "bare CR line endings survive visiting"
       #t
       (string-contains? (buffer-text (current-buffer)) "\r"))
