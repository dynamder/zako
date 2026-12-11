;;; A provider can insert a span at the display gap of a pure fold.


(let ((buffer (%buffer-create "case40")))
  (%buffer-insert! buffer 0 "abc")
  (%set-buffer-modified! buffer #f)
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (%virtual-replace buffer 1 2 "" "fold" #f #t)
  (check "provider insert succeeds" #t
         (with-handler (lambda (error) #f)
                       (%virtual-insert buffer 1 "H" "" #f #t)
                       #t))
  (check "display text" "aHc" (%buffer-text buffer))
  (check "source text" "abc" (%source-text buffer))
  (check "span count" 2 (%virtual-count buffer)))
