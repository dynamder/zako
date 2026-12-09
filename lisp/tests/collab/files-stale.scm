;;; E11: saving refuses to overwrite a file changed on disk; force saves. The
;;; quit path reports the stale buffer instead of quitting or overwriting.

(let ((path "target/collab-stale.txt")
      (buffer (get-buffer-create "session-stale.txt")))
  (set-buffer buffer)
  (set-buffer-file-name! buffer path)
  (delete-region 0 (point-max))
  (insert "local")
  (save-current-buffer)
  (check "not stale after save" #f (%buffer-stale? buffer))

  (let ((other (get-buffer-create "session-stale-external.txt")))
    (set-buffer other)
    (delete-region 0 (point-max))
    (insert "external!")
    (save-buffer-to-file path)
    (kill-buffer-object other))
  (set-buffer buffer)
  (insert "!")

  (check "stale after external write" #t (%buffer-stale? buffer))
  (check "save raises stale"
         #t
         (with-handler (lambda (error) (stale-file-error? error))
                       (save-current-buffer)
                       #f))
  (check "file kept" "external!" (file-text path))
  (check "still modified" #t (buffer-modified? buffer))

  (check "quit reports stale" (list 'stale buffer) (save-buffers-and-quit "y" '()))
  (check "quit canceled" #f (%quit?))
  (check "file untouched" "external!" (file-text path))

  (check "force save" #t (save-buffer-object buffer "" #t))
  (check "forced bytes" "local!" (file-text path))
  (check "clean after force" #f (buffer-modified? buffer))
  (check "not stale after force" #f (%buffer-stale? buffer))
  (kill-buffer-object buffer))
