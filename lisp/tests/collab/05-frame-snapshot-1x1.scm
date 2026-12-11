;;; BUG: `%frame-snapshot` underflows on frames smaller than its minimum
;;; assumed size; a 1x1 frame must still produce a snapshot string.

(test-start "05-frame-snapshot-1x1")
(%resize-frame! 1 1)
(%redisplay)
(check "snapshot on a 1x1 frame" #t (string? (%frame-snapshot)))
