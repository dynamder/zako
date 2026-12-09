;;; J4: files over the highlight threshold are plain text: the same line that
;;; is highlighted in a small file stays on the default face.
;;;
;;; The Rust test writes the large fixture first, then runs this script.

(if (file-exists? "target/big-highlight.scm")
    (begin
      (set-buffer (visit-file "target/big-highlight.scm"))
      (check-line "big text" 1 "(define (f) (+ x 1))")
      (check-face "plain face" 1 2 "default"))
    #t)
