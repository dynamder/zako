;;; BUG: scm-indent-line (TAB) runs inside a virtual Replace span. It deletes
;;; the stand-in's indentation and inserts replacement spaces as real source.

(bug-start "29-virtual-indent")
(let ((buffer (%buffer-create "bug29")))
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
