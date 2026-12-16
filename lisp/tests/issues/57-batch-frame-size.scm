;;; IGNORED: run by crates/zako/tests/issues_daemon_visibility.rs with --size 120x40.
;;; Regression for #57: --size is honored by --batch.
(if (let ((size (%frame-size)))
      (and (= 120 (vector-ref size 0)) (= 40 (vector-ref size 1))))
    #t
    (error (string-append "--batch frame size: expected #(120 40), got "
                          (value->string (%frame-size)))))
