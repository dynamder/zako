;;; `%frame-snapshot` works on a 1x1 frame.

(test-start "frame-snapshot-1x1")
(%resize-frame! 1 1)
(%redisplay)
(check "snapshot on a 1x1 frame" #t (string? (%frame-snapshot)))
