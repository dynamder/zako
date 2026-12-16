;;; doc mode: manual nodes, navigation, links, paginated tutorial and read-only rendering.

(define (contains? needle text)
  (let loop ((index 0))
    (cond
      ((> (+ index (string-length needle)) (string-length text)) #f)
      ((string=? (substring text index (+ index (string-length needle))) needle) #t)
      (else (loop (+ index 1))))))

(define (text-newlines text)
  (let loop ((index 0) (count 0))
    (if (>= index (string-length text))
        count
        (loop (+ index 1)
              (if (char=? (string-ref text index) #\newline)
                  (+ count 1)
                  count)))))

(define (find-end text needle)
  (let ((needle-length (string-length needle)))
    (let loop ((index 0))
      (cond
        ((> (+ index needle-length) (string-length text)) #f)
        ((string=? (substring text index (+ index needle-length)) needle)
         (+ index needle-length))
        (else (loop (+ index 1)))))))

(doc-open-manual)
(check "manual buffer" "*Manual*" (buffer-name (current-buffer)))
(check "manual read-only" #t (buffer-read-only? (current-buffer)))
(check "manual locked" (quote locked) (buffer-edit-mode (current-buffer)))
(check "manual header" #t (string-prefix? "File: manual" (buffer-text (current-buffer))))
(check "manual key" 'doc-open-manual (lookup-key-exact "C-c h i"))
(check "tutorial key" 'tutorial-open (lookup-key-exact "C-c h t"))
(check "scheme tutorial key" 'scheme-tutorial-open (lookup-key-exact "C-c h s"))
(check "help key" 'help-for-help (lookup-key-exact "F1"))
(check "manual link key" 'doc-next (lookup-key-exact "n"))
(check "manual ret key" 'doc-follow-link (lookup-key-exact "Enter"))
(check "manual starts with tutorial hint" #t
       (contains? "按 n 打开新手教程" (buffer-text (current-buffer))))

(doc-next)
(check "next from manual opens tutorial" "*Tutorial*" (buffer-name (current-buffer)))
(check "tutorial mode" 'tutorial-mode (major-mode))
(check "tutorial writable" #t (not (buffer-read-only? (current-buffer))))
(check "tutorial first page" #t
       (string-prefix? "新手教程 · 1/19" (buffer-text (current-buffer))))
(check "tutorial teaches page keys first" #t
       (contains? "按 PageDown" (buffer-text (current-buffer))))
(check "tutorial page footer" #t
       (contains? "PageDown/M-n 下一页" (buffer-text (current-buffer))))
(check "tutorial next key" 'tutorial-next (lookup-key-exact "PageDown"))
(check "tutorial next alt key" 'tutorial-next (lookup-key-exact "M-n"))
(check "tutorial prev key" 'tutorial-prev (lookup-key-exact "PageUp"))
(check "tutorial prev alt key" 'tutorial-prev (lookup-key-exact "M-p"))
(check "tutorial quit key" 'tutorial-quit (lookup-key-exact "C-c q"))
(tutorial-prev)
(check-echo "tutorial first page clamp" "Already at the first page")
(tutorial-next)
(check "tutorial second page" #t
       (string-prefix? "新手教程 · 2/19 · zako 的界面" (buffer-text (current-buffer))))
(insert "Z")
(check "tutorial edits mark modified" #t (buffer-modified? (current-buffer)))
(tutorial-next)
(tutorial-prev)
(check "turning pages discards practice edits" #f
       (contains? "Z新手教程" (buffer-text (current-buffer))))
(tutorial-quit)
(check "tutorial quit returns to manual" "*Manual*" (buffer-name (current-buffer)))
(check "tutorial quit restores manual node" "manual" (doc-current-node))

(doc-open-manual)
(goto-char 0)
(doc-next-link)
(doc-follow-link)
(check "follow link opens tutorial" "*Tutorial*" (buffer-name (current-buffer)))
(tutorial-quit)
(check "follow link quit returns to manual" "*Manual*" (buffer-name (current-buffer)))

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

(tutorial-open)
(check "direct tutorial open" "*Tutorial*" (buffer-name (current-buffer)))
(check "tutorial spans installed" #t
       (contains? "新手教程 · 1/19" (buffer-text (current-buffer))))
(tutorial-next)
(check "tutorial next page node" #t
       (contains? "zako 的界面" (buffer-text (current-buffer))))
(set-buffer (find-buffer "*scratch*"))
(tutorial-open)
(check "reopening tutorial keeps its page" #t
       (contains? "zako 的界面" (buffer-text (current-buffer))))
(tutorial-quit)
(check "tutorial quit restores scratch" "*scratch*" (buffer-name (current-buffer)))
(check "tutorial buffer disappears" #f (find-buffer "*Tutorial*"))

(scheme-tutorial-open)
(check "direct scheme tutorial open" "*Tutorial*" (buffer-name (current-buffer)))
(check "scheme tutorial opens with welcome" #t
       (and (string-prefix? "Steel Scheme 入门 · 1/28"
                            (buffer-text (current-buffer)))
            (contains? "欢迎！" (buffer-text (current-buffer)))
            (contains? "Lisp 的来历" (buffer-text (current-buffer)))))
(check "scheme tutorial uses scheme language" "scheme"
       (%language-id (current-buffer)))
(check "scheme tutorial enables electric pairs" #t
       (minor-mode-enabled? 'electric-pair-mode))
(tutorial-next)
(check "scheme tutorial overview page" #t
       (contains? "Steel Scheme 入门 · 2/28 · Lisp 是什么"
                  (buffer-text (current-buffer))))
(let loop ((remaining 4))
  (if (> remaining 0)
      (begin
        (tutorial-next)
        (loop (- remaining 1)))
      #f))
(check "scheme tutorial expression page" #t
       (contains? "Steel Scheme 入门 · 6/28 · 表达式和括号"
                  (buffer-text (current-buffer))))
(check "scheme tutorial evaluates on page" #t
       (let ((text (buffer-text (current-buffer)))
             (needle "(* (+ 1 2) (- 5 2))"))
         (let loop ((index 0))
           (cond
             ((> (+ index (string-length needle)) (string-length text)) #f)
             ((string=? (substring text index (+ index (string-length needle)))
                        needle)
              (goto-char (+ index (string-length needle)))
              (eval-last-sexp)
              (string=? (current-message) "=> 9"))
             (else (loop (+ index 1)))))))
(let loop ((remaining 20))
  (if (> remaining 0)
      (begin
        (tutorial-next)
        (loop (- remaining 1)))
      #f))
(check "scheme tutorial macro page" #t
       (contains? "Steel Scheme 入门 · 26/28 · 宏：让代码生成代码"
                  (buffer-text (current-buffer))))
(let ((end (find-end (buffer-text (current-buffer))
                     "(if test (begin body ...) #f)]))")))
  (check "macro definition present" #t (if end #t #f))
  (goto-char end)
  (eval-last-sexp)
  (check-echo "macro definition evaluates" "=> #<void>"))
(let ((end (find-end (buffer-text (current-buffer)) "(my-when #t (+ 1 2))")))
  (goto-char end)
  (eval-last-sexp)
  (check-echo "macro expands and runs" "=> 3"))
(let ((end (find-end (buffer-text (current-buffer))
                     "(my-when #f (error \"boom\"))")))
  (goto-char end)
  (eval-last-sexp)
  (check-echo "macro leaves unselected branch unevaluated" "=> #false"))
(tutorial-quit)
(check "scheme tutorial quit restores scratch" "*scratch*" (buffer-name (current-buffer)))
(check "scheme tutorial buffer disappears" #f (find-buffer "*Tutorial*"))

(tutorial-open)
(tutorial-next)
(scheme-tutorial-open)
(check "switching tutorial resets to its first page" #t
       (string-prefix? "Steel Scheme 入门 · 1/28"
                       (buffer-text (current-buffer))))
(tutorial-quit)
(check "switching tutorials still restores scratch" "*scratch*"
       (buffer-name (current-buffer)))

(let ((pages
        (filter (lambda (id)
                  (or (string-prefix? "tutorial" id)
                      (string-prefix? "scheme-tutorial" id)))
                (doc-order))))
  (for-each
    (lambda (id)
      (let ((lines (text-newlines (doc-node-text id))))
        (check (string-append "tutorial page has a reasonable length: " id)
               #t
               (and (>= lines 15) (<= lines 35)))))
    pages))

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
 '("reference-primitives" "reference-commands" "reference-scheme-api"
   "isearch" "query-replace" "kill-ring" "virtual-content" "scheme-mode"
   "design" "architecture" "language-architecture" "testing" "collaboration"
   "isearch-internals" "query-replace-internals" "kill-ring-internals"
   "virtual-content-internals" "scm-mode-internals"))
