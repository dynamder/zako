;;; virtual-content.scm --- provider spans, region movement and isolation.

(let ((buffer (%buffer-create "vt")))
  (%buffer-insert! buffer 0 "abcd")
  (%session-focus-buffer! buffer)
  (%set-buffer-point! buffer 2)
  (%undo-boundary! buffer)

  (check "key C-c v C-f" 'forward-char-cross-region
         (lookup-key-exact "C-c v C-f"))
  (check "key C-c v C-n" 'next-line-cross-region
         (lookup-key-exact "C-c v C-n"))
  (check "key C-c v C-@" 'toggle-point-region
         (lookup-key-exact "C-c v C-@"))
  (check "C-v stays scroll-up" 'scroll-up (lookup-key-exact "C-v"))

  (let ((span (%virtual-insert buffer 2 "XY" "" #t #t)))
    (check "display text" "abXYcd" (%buffer-text buffer))
    (check "source text" "abcd" (%source-text buffer))
    (check "real segment before span" 2 (%source-pos buffer 2))
    (check "span text" "XY" (%virtual-text buffer span))
    (check "span at position" span (%virtual-span-at buffer 2))
    (check-mode-line "mode line region"
                     " vt  fundamental-mode  L1:3  *  [R]")

    (%set-buffer-point! buffer 2)
    (check "display move enters span" 3
           (begin (%buffer-move-graphemes-display! buffer 1) (%buffer-point buffer)))
    (check "region is span" span (%point-region buffer))
    (check "display move leaves span" 4
           (begin (%buffer-move-graphemes-display! buffer 1) (%buffer-point buffer)))
    (check "region is real" #f (%point-region buffer))

    (%set-buffer-point! buffer 2)
    (check "toggle enters span" #t (%toggle-point-region! buffer))
    (check "toggle region" span (%point-region buffer))
    (check "toggle leaves span" #t (%toggle-point-region! buffer))
    (check "toggle region real" #f (%point-region buffer))

    (%set-buffer-modified! buffer #f)
    (%set-point-region! buffer 3 span)
    (%buffer-insert! buffer 3 "Q")
    (check "virtual edit display" "abXQYcd" (%buffer-text buffer))
    (check "virtual edit source" "abcd" (%source-text buffer))
    (check "virtual edit not modified" #f (%buffer-modified? buffer))
    (check "virtual edit undo" #t (%buffer-undo! buffer))
    (check "undo restores display" "abXYcd" (%buffer-text buffer))
    (check "undo keeps source" "abcd" (%source-text buffer))
    (check "virtual edit redo" #t (%buffer-redo! buffer))
    (check "redo restores virtual edit" "abXQYcd" (%buffer-text buffer))
    (check "redo keeps source" "abcd" (%source-text buffer))
    (check "virtual edit undo after redo" #t (%buffer-undo! buffer))
    (check "second undo restores display" "abXYcd" (%buffer-text buffer))
    (check "second undo keeps source" "abcd" (%source-text buffer))

    (check "remove span" #t (%virtual-remove buffer span))
    (check "remove restores display" "abcd" (%buffer-text buffer))
    (check "remove keeps source" "abcd" (%source-text buffer))))

;; Range commands are region-local: killing real text leaves a hint intact.
(let ((buffer (%buffer-create "vk")))
  (%buffer-insert! buffer 0 "abcd")
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (%virtual-insert buffer 2 "XY" "" #f #f)
  (%set-buffer-point! buffer 1)
  (kill-line)
  (check "kill-line display skips hint" "aXY" (%buffer-text buffer))
  (check "kill-line source" "a" (%source-text buffer)))

(let ((buffer (%buffer-create "vw")))
  (%buffer-insert! buffer 0 "ab cd")
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (%virtual-insert buffer 2 "XY" "" #f #f)
  (%set-buffer-point! buffer 0)
  (kill-word)
  (check "kill-word display skips hint" "XY cd" (%buffer-text buffer))
  (check "kill-word source" " cd" (%source-text buffer)))

;; A selection whose endpoints are in different regions is rejected.
(let ((buffer (%buffer-create "vc")))
  (%buffer-insert! buffer 0 "abcd")
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (let ((span (%virtual-insert buffer 2 "XY" "" #t #t)))
    (%set-buffer-point! buffer 1)
    (%set-buffer-mark! buffer 1)
    (%set-point-region! buffer 3 span)
    (check "cross-region kill errors" #t
           (with-handler (lambda (error) #t)
             (kill-region)
             #f))))

;; Search is region-local: real matches cannot cross a hint, virtual matches
;; only see the span text.
(let ((buffer (%buffer-create "vs")))
  (%buffer-insert! buffer 0 "abcd")
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (let ((span (%virtual-insert buffer 2 "XY" "" #t #t)))
    (%set-buffer-point! buffer 0)
    (check "real search skips virtual text" #f (search-forward "X"))
    (check "real search cannot cross span" #f (search-forward "bc"))
    (check "real search finds after span" (vector 4 6) (search-forward "cd"))
    (check "real search leaves region real" #f (point-region buffer))
    (%set-point-region! buffer 2 span)
    (check "virtual search stays in span" #f (search-forward "c"))
    (check "virtual search finds span text" (vector 3 4) (search-forward "Y"))
    (check "virtual search keeps region" span (point-region buffer))))

;; Replacement follows the same region rules; a real replace never rewrites a
;; hint, and a virtual replace leaves the saved source alone.
(let ((buffer (%buffer-create "vq")))
  (%buffer-insert! buffer 0 "abcd")
  (%session-focus-buffer! buffer)
  (set-buffer buffer)
  (let ((span (%virtual-insert buffer 2 "XY" "" #t #t)))
    (%set-buffer-point! buffer 0)
    (check "real replace cannot cross span" 0
           (query-replace-all 'literal "bc" "ZZ"))
    (check "real replace skips virtual text" "abXYcd" (%buffer-text buffer))
    (check "real replace after span" 1
           (query-replace-all 'literal "cd" "CD"))
    (check "real replace display" "abXYCD" (%buffer-text buffer))
    (check "real replace source" "abCD" (%source-text buffer))
    (%set-point-region! buffer 2 span)
    (check "virtual replace in span" 1
           (query-replace-all 'literal "X" "Q"))
    (check "virtual replace display" "abQYCD" (%buffer-text buffer))
    (check "virtual replace source" "abCD" (%source-text buffer))))

(check "done" #t #t)
