;;; doc mode: manual nodes, navigation, links and read-only rendering.

(define (contains? needle text)
  (let loop ((index 0))
    (cond
      ((> (+ index (string-length needle)) (string-length text)) #f)
      ((string=? (substring text index (+ index (string-length needle))) needle) #t)
      (else (loop (+ index 1))))))

(doc-open-manual)
(check "manual buffer" "*Manual*" (buffer-name (current-buffer)))
(check "manual read-only" #t (buffer-read-only? (current-buffer)))
(check "manual locked" (quote locked) (buffer-edit-mode (current-buffer)))
(check "manual header" #t (string-prefix? "File: manual" (buffer-text (current-buffer))))
(check "manual key" 'doc-open-manual (lookup-key-exact "C-c h i"))
(check "help key" 'help-for-help (lookup-key-exact "F1"))
(check "manual link key" 'doc-next (lookup-key-exact "n"))
(check "manual ret key" 'doc-follow-link (lookup-key-exact "Enter"))

(doc-next)
(check "next from manual" "kill-ring" (doc-current-node))
(doc-next)
(check "next section" "kill-ring/1-目标与不变量" (doc-current-node))
(doc-prev)
(check "prev section" "kill-ring" (doc-current-node))
(doc-up)
(check "up to manual" "manual" (doc-current-node))

(doc-open-manual)
(goto-char 0)
(doc-next-link)
(doc-follow-link)
(check "follow link" "kill-ring" (doc-current-node))

(let ((before (buffer-text (current-buffer))))
  (insert "x")
  (check "read-only text" before (buffer-text (current-buffer)))
  (check-echo "read-only echo" "buffer is locked"))

(doc-open "kill-ring/2-数据模型")
(check "table node" "kill-ring/2-数据模型" (doc-current-node))
(check "table labels" #t (contains? "◆ 状态: kill-ring" (buffer-text (current-buffer))))
(check "table header names" #t (contains? "  形态:" (buffer-text (current-buffer))))

(describe-command 'doc-next)
(check "help buffer" "*Help*" (buffer-name (current-buffer)))
(check "help read-only" #t (buffer-read-only? (current-buffer)))
(check "help text" #t (string-prefix? "doc-next" (buffer-text (current-buffer))))

(set-buffer (find-buffer "*scratch*"))
(doc-open-manual)
(doc-quit)
(check "quit restores scratch" "*scratch*" (buffer-name (current-buffer)))
