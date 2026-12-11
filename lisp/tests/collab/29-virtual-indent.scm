;;; TAB inside a virtual Replace span is a no-op: it changes neither the
;;; stand-in nor the source.


(let ((buffer (%buffer-create "case29")))
  (%buffer-insert! buffer 0 "  (foo)\n")
  (%set-buffer-modified! buffer #f)
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (scm-mode)
  (%set-buffer-point! buffer 1)
  (virtualize-region)
  (scm-indent-line)
  (check "display text" "  (foo)\n" (%buffer-text buffer))
  (check "source text" "  (foo)\n" (%source-text buffer))
  (check "modified" #f (%buffer-modified? buffer)))
