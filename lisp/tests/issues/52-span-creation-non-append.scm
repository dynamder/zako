;;; Regression for #52: non-append and fixed-gap span creation must stay near-linear.

(define (measure-insert label base count starter)
  (let ((buffer (get-buffer-create label)))
    (set-buffer buffer)
    (insert (make-string 1000000 #\a))
    (scm-mode)
    (let ((start (%now-ms)))
      (let loop ((index 0))
        (if (< index count)
            (begin
              (starter buffer index)
              (loop (+ index 1)))
            #t))
      (let ((elapsed (- (%now-ms) start)))
        (display (string-append label " " (number->string elapsed) " ms\n"))
        (check (string-append label " count") count (%virtual-count buffer))
        (kill-buffer-object buffer)
        elapsed))))

(let* ((insert-desc-10k (measure-insert "issue52-desc-10k" 0 10000
                       (lambda (buffer index)
                         (%virtual-insert buffer (- 500000 index) "x" "" #f #f))))
       (insert-desc-20k (measure-insert "issue52-desc-20k" 0 20000
                       (lambda (buffer index)
                         (%virtual-insert buffer (- 500000 index) "x" "" #f #f))))
       (replace-desc-10k (measure-insert "issue52-replace-desc-10k" 0 10000
                          (lambda (buffer index)
                            (%virtual-replace buffer (- 500000 index) (- 500000 index) "x" "" #f #f))))
       (replace-desc-20k (measure-insert "issue52-replace-desc-20k" 0 20000
                          (lambda (buffer index)
                            (%virtual-replace buffer (- 500000 index) (- 500000 index) "x" "" #f #f))))
       (zero-10k (measure-insert "issue52-gap-zero-10k" 0 10000
                   (lambda (buffer index)
                     (%virtual-insert buffer 0 "x" "" #f #f)))))
  (check "descending insert 10k stays bounded" #t (< insert-desc-10k 600))
  (check "descending insert 20k stays near-linear" #t (< insert-desc-20k 1500))
  (check "descending replace 10k stays bounded" #t (< replace-desc-10k 600))
  (check "descending replace 20k stays near-linear" #t (< replace-desc-20k 1500))
  (check "fixed gap insert 10k stays bounded" #t (< zero-10k 350)))
