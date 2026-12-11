;;; BUG: a line that consists only of a virtual span gives inverted Real line
;;; bounds, so kill-line / line commands see a backwards range.

(bug-start "32-virtual-line-bounds")
(let ((buffer (%buffer-create "bug32")))
  (%buffer-insert! buffer 0 "XY\n")
  (%set-buffer-modified! buffer #f)
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (%virtual-replace buffer 0 2 "XY" "" #f #t)
  (%set-buffer-point! buffer 2)
  (let ((bounds (%region-line-bounds buffer 2 #f)))
    (check "line bounds start <= end" #t
           (<= (vector-ref bounds 0) (vector-ref bounds 1)))
    (check "line bounds stay inside the buffer" #t
           (<= (vector-ref bounds 1) (%buffer-length buffer))))
  (check "kill-line does not error" #t
         (with-handler (lambda (error) #f) (kill-line) #t)))
