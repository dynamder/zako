;;; Indenting inside a virtual Replace span does not rewrite the source.


(let ((buffer (%buffer-create "case38")))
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
