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
(check "next from manual" "tutorial-start" (doc-current-node))
(doc-next)
(check "next section" "tutorial-start/1-终端编辑器是什么" (doc-current-node))
(doc-prev)
(check "prev section" "tutorial-start" (doc-current-node))
(doc-up)
(check "up to manual" "manual" (doc-current-node))

(doc-open-manual)
(goto-char 0)
(doc-next-link)
(doc-follow-link)
(check "follow link" "tutorial-start" (doc-current-node))

(let ((before (buffer-text (current-buffer))))
  (insert "x")
  (check "read-only text" before (buffer-text (current-buffer)))
  (check-echo "read-only echo" "buffer is locked"))

(doc-open "kill-ring-internals/1-数据模型")
(check "table node" "kill-ring-internals/1-数据模型" (doc-current-node))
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

(for-each
 (lambda (id)
   (doc-open id)
   (check (string-append "chapter " id) id (doc-current-node))
   (check (string-append "chapter header " id)
          #t
          (string-prefix? (string-append "File: " id) (buffer-text (current-buffer))))
   (check (string-append "chapter text " id)
          #t
          (> (buffer-size (current-buffer)) 0)))
 '("tutorial-start" "tutorial-editing" "tutorial-scheme" "tutorial-extend"
   "reference-primitives" "reference-commands" "reference-scheme-api"
   "isearch" "query-replace" "kill-ring" "virtual-content" "scheme-mode"
   "design" "architecture" "language-architecture" "testing" "collaboration"
   "isearch-internals" "query-replace-internals" "kill-ring-internals"
   "virtual-content-internals" "scm-mode-internals"))
