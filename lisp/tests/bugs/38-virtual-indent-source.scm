;;; BUG: indent inside a virtual Replace span deletes the stand-in and inserts
;;; the new indentation as real source text, making source and display diverge.

(bug-start "38-virtual-indent-source")
(let ((buffer (%buffer-create "bug38")))
  (%buffer-insert! buffer 0 "(define (f)\n (foo))\n")
  (%set-buffer-modified! buffer #f)
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (scm-mode)
  (%set-buffer-point! buffer 14)
  (virtualize-region)
  (scm-indent-line)
  (check "source text" "(define (f)\n (foo))\n" (%source-text buffer))
  (check "modified" #f (%buffer-modified? buffer)))
