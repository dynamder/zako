;;; doc.scm --- the in-editor manual reader and help commands.

(require "util.scm")
(require "vars.scm")
(require "messages.scm")
(require "hooks.scm")
(require "keymap.scm")
(require "buffer.scm")
(require "window.scm")
(require "modes.scm")
(require "minibuffer.scm")
(require "files.scm")
(require "isearch.scm")

(define *doc-index* '())
(define *doc-chapters* '())
(define *doc-loaded-chapters* '())
(define *doc-texts* '())
(define *doc-meta* '())
(define *doc-order* '())
(define *doc-index-loaded* #f)
(define *doc-return* #f)
(define *doc-history* '())
(define *tutorial-return* #f)
(define *tutorial-node* #f)
(define *tutorial-chapters* (list "tutorial" "scheme-tutorial"))

(define-buffer-local *doc-node* #f)
(define-buffer-local *doc-links* '())

;; --- index and metadata --------------------------------------------------

(define (doc-drop items count)
  (if (= count 0)
      items
      (doc-drop (cdr items) (- count 1))))

(define (doc-flat-chapter chapter)
  (let ((id (list-ref chapter 1))
        (source (list-ref chapter 3))
        (nodes (doc-drop chapter 5)))
    (map (lambda (node)
           (list (list-ref node 1)
                 (list-ref node 2)
                 (list-ref node 3)
                 id
                 source))
         nodes)))

(define (doc-flat chapters)
  (if (null? chapters)
      '()
      (append (doc-flat-chapter (car chapters))
              (doc-flat (cdr chapters)))))

(define (doc-build-meta! flat)
  (let loop ((rest flat) (previous #f) (out '()))
    (if (null? rest)
        (set! *doc-meta* out)
        (let* ((item (car rest))
               (id (list-ref item 0))
               (title (list-ref item 1))
               (line (list-ref item 2))
               (chapter (list-ref item 3))
               (source (list-ref item 4))
               (next (if (null? (cdr rest))
                         #f
                         (list-ref (car (cdr rest)) 0)))
               (kind (cond ((string=? id "manual") 'manual)
                           ((string=? id chapter) 'chapter)
                           (else 'section)))
               (up (cond ((eq? kind 'manual) #f)
                         ((eq? kind 'chapter) "manual")
                         (else chapter)))
               (meta (vector id title chapter source kind previous next up line)))
          (loop (cdr rest) id (cons (cons id meta) out))))))

(define (doc-register-index data)
  (set! *doc-index* data)
  (set! *doc-texts* '())
  (set! *doc-chapters* '())
  (set! *doc-loaded-chapters* '())
  (let ((flat (doc-flat (cdr data))))
    (set! *doc-order* (map car flat))
    (doc-build-meta! flat))
  data)

(define (doc-register-chapter data)
  (let* ((id (list-ref data 1))
         (nodes (doc-drop data 2)))
    (set! *doc-chapters* (cons data (alist-remove id *doc-chapters*)))
    (set! *doc-loaded-chapters* (cons id *doc-loaded-chapters*))
    (for-each
      (lambda (node)
        (let ((node-id (list-ref node 1))
              (text (list-ref node 2))
              (spans (list-ref node 3))
              (links (list-ref node 4)))
          (set! *doc-texts*
                (cons (cons node-id (list text spans links))
                      (alist-remove node-id *doc-texts*)))))
      nodes)
    id))

(define (doc-meta id)
  (let ((entry (assoc id *doc-meta*)))
    (if entry (cdr entry) #f)))

(define (doc-node-entry id)
  (let ((entry (assoc id *doc-texts*)))
    (if entry (cdr entry) #f)))

(define (doc-title-or-dash id)
  (if id
      (let ((meta (doc-meta id)))
        (if meta (doc-shorten (vector-ref meta 1)) "-"))
      "-"))

(define (doc-shorten text)
  (if (> (string-length text) 18)
      (string-append (substring text 0 16) "...")
      text))

(define (doc-header-text meta)
  (let ((chapter (vector-ref meta 2))
        (title (vector-ref meta 1))
        (prev (vector-ref meta 5))
        (next (vector-ref meta 6))
        (up (vector-ref meta 7)))
    (string-append
      "File: " chapter "    Node: " (doc-shorten title) "\n"
      "Next: " (doc-title-or-dash next)
      "  Prev: " (doc-title-or-dash prev) "\n"
      "Up: " (doc-title-or-dash up)
      "\n\n")))

;; --- loading -------------------------------------------------------------

(define (doc-dir)
  (with-handler (lambda (error) #f) (%doc-dir)))

(define (doc-malformed label detail)
  (error (string-append "Manual " label " is malformed: " detail)))

(define (doc-proper-list? value)
  (let loop ((rest value))
    (cond ((null? rest) #t)
          ((pair? rest) (loop (cdr rest)))
          (else #f))))

(define (doc-list-at-least? value count)
  (and (doc-proper-list? value)
       (>= (length value) count)))

(define (doc-validate-node-meta node label)
  (if (not (and (doc-list-at-least? node 4)
                (equal? (car node) 'node)
                (string? (list-ref node 1))
                (string? (list-ref node 2))
                (number? (list-ref node 3))))
      (doc-malformed label "invalid node entry")
      #t))

(define (doc-validate-chapter-meta chapter label)
  (if (not (and (doc-list-at-least? chapter 5)
                (equal? (car chapter) 'chapter)
                (string? (list-ref chapter 1))
                (string? (list-ref chapter 2))
                (string? (list-ref chapter 3))
                (number? (list-ref chapter 4))))
      (doc-malformed label "invalid chapter entry")
      (begin
        (for-each (lambda (node)
                    (doc-validate-node-meta node label))
                  (doc-drop chapter 5))
        #t)))

(define (doc-validate-index data label)
  (if (not (and (doc-list-at-least? data 1)
                (equal? (car data) 'index)))
      (doc-malformed label "expected (index ...)")
      (begin
        (for-each (lambda (chapter)
                    (doc-validate-chapter-meta chapter label))
                  (cdr data))
        #t)))

(define (doc-validate-span span label)
  (if (not (and (doc-list-at-least? span 3)
                (number? (list-ref span 0))
                (number? (list-ref span 1))
                (string? (list-ref span 2))))
      (doc-malformed label "invalid node span")
      #t))

(define (doc-validate-link link label)
  (if (not (and (doc-list-at-least? link 3)
                (number? (list-ref link 0))
                (number? (list-ref link 1))
                (string? (list-ref link 2))))
      (doc-malformed label "invalid node link")
      #t))

(define (doc-validate-node node label)
  (if (not (and (doc-list-at-least? node 5)
                (equal? (car node) 'node)
                (string? (list-ref node 1))
                (string? (list-ref node 2))
                (doc-proper-list? (list-ref node 3))
                (doc-proper-list? (list-ref node 4))))
      (doc-malformed label "invalid node entry")
      (begin
        (for-each (lambda (span)
                    (doc-validate-span span label))
                  (list-ref node 3))
        (for-each (lambda (link)
                    (doc-validate-link link label))
                  (list-ref node 4))
        #t)))

(define (doc-validate-chapter data label)
  (if (not (and (doc-list-at-least? data 2)
                (equal? (car data) 'chapter)
                (string? (list-ref data 1))))
      (doc-malformed label "expected (chapter ...)")
      (begin
        (for-each (lambda (node)
                    (doc-validate-node node label))
                  (doc-drop data 2))
        #t)))

(define (doc-read-datum path label)
  (let ((result
         (with-handler
           (lambda (error) (cons 'error (value->string error)))
           (cons 'ok (%read-datum (%read-file path))))))
    (if (eq? (car result) 'ok)
        (cdr result)
        (doc-malformed label (cdr result)))))

(define (doc-file-path name)
  (let ((dir (doc-dir)))
    (if dir
        (let ((path (string-append dir "/" name)))
          (if (file-exists? path) path #f))
        #f)))

(define (doc-ensure-index)
  (if *doc-index-loaded*
      #t
      (let ((path (doc-file-path "index.scm")))
        (if (not path)
            (error "Manual is not installed")
            (let ((data (doc-read-datum path "index")))
              (doc-validate-index data "index")
              (doc-register-index data)
              (set! *doc-index-loaded* #t)
              #t)))))

(define (doc-load-chapter id)
  (if (member id *doc-loaded-chapters*)
      #t
      (let ((path (doc-file-path (string-append id ".scm"))))
        (if (not path)
            (error (string-append "Manual chapter is missing: " id))
            (let* ((label (string-append "chapter " id))
                   (data (doc-read-datum path label)))
              (doc-validate-chapter data label)
              (doc-register-chapter data)
              #t)))))

(define (doc-node-text id)
  (doc-ensure-index)
  (let ((meta (doc-meta id)))
    (if meta (doc-load-chapter (vector-ref meta 2)) #f))
  (let ((entry (doc-node-entry id)))
    (if entry (list-ref entry 0) #f)))

(define (doc-history)
  *doc-history*)

(define (doc-order)
  *doc-order*)

(define (doc-links)
  (*doc-links*))

;; --- rendering -----------------------------------------------------------

(define (doc-mode)
  (set-major-mode! 'doc-mode "Manual")
  (use-local-map doc-mode-map)
  (run-hooks 'after-change-major-mode-hook))

(define (help-mode)
  (set-major-mode! 'help-mode "Help")
  (use-local-map help-mode-map)
  (run-hooks 'after-change-major-mode-hook))

(define (tutorial-mode)
  (set-major-mode! 'tutorial-mode "Tutorial")
  (use-local-map tutorial-mode-map)
  (run-hooks 'after-change-major-mode-hook))

(define (doc-manual-buffer?)
  (string=? (buffer-name (current-buffer)) "*Manual*"))

(define (tutorial-buffer?)
  (string=? (buffer-name (current-buffer)) "*Tutorial*"))

(define (tutorial-chapter? chapter)
  (if (member chapter *tutorial-chapters*) #t #f))

(define (doc-current-node)
  (if (doc-manual-buffer?) (*doc-node*) #f))

(define (doc-render id)
  (let ((meta (doc-meta id)))
    (if (not meta)
        (message (string-append "No manual node: " id))
        (begin
          (doc-load-chapter (vector-ref meta 2))
          (let ((entry (doc-node-entry id)))
            (if (not entry)
                (message (string-append "No manual text: " id))
                (let* ((buffer (or (find-buffer "*Manual*")
                                   (get-buffer-create "*Manual*")))
                       (header (doc-header-text meta))
                       (header-length (string-length header))
                       (text (list-ref entry 0))
                       (spans (list-ref entry 1))
                       (links (list-ref entry 2)))
                  (set-buffer buffer)
                  (doc-mode)
                  (set-buffer-edit-mode! buffer (quote writable))
                  (set-buffer-text! buffer "")
                  (insert header)
                  (insert text)
                  (%overlay-add buffer 0 header-length "doc-header")
                  (for-each
                    (lambda (span)
                      (%overlay-add buffer
                                    (+ header-length (list-ref span 0))
                                    (+ header-length (list-ref span 1))
                                    (list-ref span 2)))
                    spans)
                  (set-buffer-local!
                    '*doc-links*
                    (map (lambda (link)
                           (list (+ header-length (list-ref link 0))
                                 (+ header-length (list-ref link 1))
                                 (list-ref link 2)))
                         links))
                  (set-buffer-local! '*doc-node* id)
                  (set-buffer-modified! buffer #f)
                  (set-buffer-edit-mode! buffer (quote locked))
                  (goto-char 0)
                  (message (vector-ref meta 1)))))))))

(define (doc-show id push)
  (doc-ensure-index)
  (let ((meta (doc-meta id)))
    (if (not meta)
        (message (string-append "No manual node: " id))
        (begin
          (if (and push (doc-current-node))
              (set! *doc-history* (cons (doc-current-node) *doc-history*)))
          (if (tutorial-chapter? (vector-ref meta 2))
              (tutorial-open-node id)
              (doc-render id))))))

(define (doc-open id)
  (doc-show id #f))

(define (doc-open-manual)
  (if (not (doc-manual-buffer?))
      (set! *doc-return* (cons (current-buffer) (point))))
  (doc-show "manual" #f))

(define (tutorial-chapter-title chapter)
  (let ((meta (doc-meta chapter)))
    (if meta (vector-ref meta 1) chapter)))

(define (tutorial-pages chapter)
  (filter (lambda (id)
            (let ((meta (doc-meta id)))
              (and meta (string=? (vector-ref meta 2) chapter))))
          *doc-order*))

(define (tutorial-position id pages)
  (let loop ((rest pages) (index 0))
    (cond
      ((null? rest) #f)
      ((string=? (car rest) id) index)
      (else (loop (cdr rest) (+ index 1))))))

(define (tutorial-render-page id)
  (doc-ensure-index)
  (let ((meta (doc-meta id)))
    (if (not meta)
        (error (string-append "Tutorial page is missing: " id))
        (begin
          (doc-load-chapter (vector-ref meta 2))
          (let ((entry (doc-node-entry id)))
            (if (not entry)
                (error "Tutorial is missing its text")
                (let* ((chapter (vector-ref meta 2))
                       (chapter-title (tutorial-chapter-title chapter))
                       (pages (tutorial-pages chapter))
                       (index (tutorial-position id pages))
                       (total (length pages))
                       (title (vector-ref meta 1))
                       (label (string-append
                                chapter-title
                                " · "
                                (number->string (+ index 1))
                                "/"
                                (number->string total)
                                (if (string=? title chapter-title)
                                    ""
                                    (string-append " · " title))))
                       (header (string-append label "\n\n"))
                       (footer "PageDown/M-n 下一页   PageUp/M-p 上一页   C-c q 退出\n")
                       (header-length (string-length header))
                       (text (list-ref entry 0))
                       (spans (list-ref entry 1))
                       (buffer (or (find-buffer "*Tutorial*")
                                   (get-buffer-create "*Tutorial*"))))
                  (set-buffer buffer)
                  (set-buffer-edit-mode! buffer (quote writable))
                  (set-buffer-text! buffer "")
                  (insert header)
                  (insert text)
                  (insert footer)
                  (for-each
                    (lambda (span)
                      (%overlay-add
                        buffer
                        (+ header-length (list-ref span 0))
                        (+ header-length (list-ref span 1))
                        (list-ref span 2)))
                    spans)
                  (tutorial-mode)
                  (if (string=? chapter "scheme-tutorial")
                      (begin
                        (%set-buffer-language! buffer "scheme")
                        (electric-pair-mode 1))
                      (%set-buffer-language! buffer ""))
                  (set! *tutorial-node* id)
                  (set-buffer-modified! buffer #f)
                  (goto-char 0)
                  (message label))))))))

(define (tutorial-open-node id)
  (doc-ensure-index)
  (let ((meta (doc-meta id)))
    (if (not meta)
        (error (string-append "Tutorial page is missing: " id))
        (let ((chapter (vector-ref meta 2)))
          (if (not (tutorial-chapter? chapter))
              (error (string-append "Not a tutorial page: " id))
              (begin
                (if (not (tutorial-buffer?))
                    (set! *tutorial-return* (cons (current-buffer) (point))))
                (let ((existing (find-buffer "*Tutorial*")))
                  (if (and existing
                           *tutorial-node*
                           (string=? *tutorial-node* id))
                      (begin
                        (set-buffer existing)
                        (message (vector-ref meta 1)))
                      (tutorial-render-page id)))))))))

(define (tutorial-open-chapter chapter)
  (doc-ensure-index)
  (let ((chapter-meta (doc-meta chapter)))
    (if (not chapter-meta)
        (error (string-append "Tutorial is missing: " chapter))
        (begin
          (if (not (tutorial-buffer?))
              (set! *tutorial-return* (cons (current-buffer) (point))))
          (let* ((existing (find-buffer "*Tutorial*"))
                 (current-meta (and existing
                                    *tutorial-node*
                                    (doc-meta *tutorial-node*)))
                 (same-chapter (and current-meta
                                    (string=? (vector-ref current-meta 2) chapter))))
            (if same-chapter
                (begin
                  (set-buffer existing)
                  (message (vector-ref chapter-meta 1)))
                (tutorial-render-page (car (tutorial-pages chapter)))))))))

(define (tutorial-open)
  (tutorial-open-chapter "tutorial"))

(define (scheme-tutorial-open)
  (tutorial-open-chapter "scheme-tutorial"))

(define (tutorial-neighbor offset)
  (if (or (not *tutorial-node*) (not (find-buffer "*Tutorial*")))
      (message "Tutorial is not open")
      (let* ((meta (doc-meta *tutorial-node*))
             (chapter (vector-ref meta 2))
             (pages (tutorial-pages chapter))
             (index (tutorial-position *tutorial-node* pages))
             (target (+ index offset)))
        (cond
          ((< target 0) (message "Already at the first page"))
          ((>= target (length pages)) (message "Already at the last page"))
          (else (tutorial-render-page (list-ref pages target)))))))

(define (tutorial-next)
  (tutorial-neighbor 1))

(define (tutorial-prev)
  (tutorial-neighbor -1))

(define (tutorial-quit)
  (let ((return *tutorial-return*)
        (tutorial (find-buffer "*Tutorial*")))
    (set! *tutorial-return* #f)
    (set! *tutorial-node* #f)
    (cond
      ((and return (doc-live-buffer? (car return)))
       (set-buffer (car return))
       (goto-char (cdr return)))
      (return
       (set-buffer (or (find-buffer "*scratch*")
                       (get-buffer-create "*scratch*"))))
      (else #f))
    (if (and tutorial (not (tutorial-buffer?)))
        (kill-buffer-object tutorial)
        #f)
    (message "Quit")))

(define (tutorial-clear-modified)
  (if (and (tutorial-buffer?) (buffer-modified? (current-buffer)))
      (begin
        (set-buffer-modified! (current-buffer) #f)
        #t)
      #f))

(define (doc-next)
  (let ((meta (doc-meta (*doc-node*))))
    (if (and meta (vector-ref meta 6))
        (doc-show (vector-ref meta 6) #t)
        (message "No next node"))))

(define (doc-prev)
  (let ((meta (doc-meta (*doc-node*))))
    (if (and meta (vector-ref meta 5))
        (doc-show (vector-ref meta 5) #t)
        (message "No previous node"))))

(define (doc-up)
  (let ((meta (doc-meta (*doc-node*))))
    (if (and meta (vector-ref meta 7))
        (doc-show (vector-ref meta 7) #t)
        (message "Already at the top"))))

(define (doc-menu)
  (doc-show "manual" #t))

(define (doc-back)
  (if (null? *doc-history*)
      (message "No previous node")
      (let ((id (car *doc-history*)))
        (set! *doc-history* (cdr *doc-history*))
        (doc-render id))))

(define (doc-live-buffer? buffer)
  (if (member buffer (buffer-list)) #t #f))

(define (doc-quit)
  (let ((return *doc-return*))
    (set! *doc-return* #f)
    (set! *doc-history* '())
    (cond
      ((and return (doc-live-buffer? (car return)))
       (set-buffer (car return))
       (goto-char (cdr return)))
      (return
       (set-buffer (or (find-buffer "*scratch*")
                       (get-buffer-create "*scratch*"))))
      (else #f))
    (message "Quit")))

(define (doc-string-before text separator)
  (let loop ((index 0))
    (if (> (+ index (string-length separator)) (string-length text))
        text
        (if (string=? (substring text index (+ index (string-length separator)))
                      separator)
            (substring text 0 index)
            (loop (+ index 1))))))

(define (doc-goto-interactive)
  (let* ((candidates
           (map (lambda (id)
                  (let ((meta (doc-meta id)))
                    (string-append id " — " (vector-ref meta 1))))
                *doc-order*))
         (choice (completing-read "Go to node: " "" candidates)))
    (if (string=? choice "")
        (message "Quit")
        (doc-show (doc-string-before choice " — ") #t))))

(define (doc-edit-source)
  (let* ((meta (doc-meta (*doc-node*)))
         (source (if meta (vector-ref meta 3) #f))
         (line (if meta (vector-ref meta 8) 1)))
    (if (not source)
        (message "No source file for this node")
        (let ((path (expand-file-name (string-append "docs/" source))))
          (if (file-exists? path)
              (begin
                (visit-file path)
                (goto-char (car (line-bounds (- line 1))))
                (message (string-append "Source: " path)))
              (message (string-append "Source not available: " path)))))))

(define (doc-help)
  (message "n/p next/prev  u up  m menu  g goto  l back  s search  e source  q quit"))

;; --- links ---------------------------------------------------------------

(define (doc-link-at position)
  (find-first
    (lambda (link)
      (and (<= (list-ref link 0) position)
           (< position (list-ref link 1))))
    (*doc-links*)))

(define (doc-follow-link)
  (let ((link (doc-link-at (point))))
    (if (not link)
        (message "No link here")
        (let ((target (list-ref link 2)))
          (cond
            ((string-prefix? "url:" target)
             (message (string-append "External link: "
                                     (substring target 4 (string-length target)))))
            ((string-prefix? "file:" target)
             (message (string-append "File link: "
                                     (substring target 5 (string-length target)))))
            (else
             (doc-show target #t)))))))

(define (doc-next-link)
  (let ((link (find-first
                (lambda (link) (> (list-ref link 0) (point)))
                (*doc-links*))))
    (if link
        (goto-char (list-ref link 0))
        (message "No next link"))))

(define (doc-prev-link)
  (let loop ((rest (*doc-links*)) (found #f))
    (if (null? rest)
        (if found
            (goto-char (list-ref found 0))
            (message "No previous link"))
        (if (< (list-ref (car rest) 0) (point))
            (loop (cdr rest) (car rest))
            (loop (cdr rest) found)))))

;; --- help buffers --------------------------------------------------------

(define (doc-show-help-text title text)
  (if (not (doc-manual-buffer?))
      (set! *doc-return* (cons (current-buffer) (point))))
  (let ((buffer (or (find-buffer "*Help*")
                    (get-buffer-create "*Help*"))))
    (set-buffer buffer)
    (help-mode)
    (set-buffer-edit-mode! buffer (quote writable))
    (set-buffer-text! buffer "")
    (insert title)
    (insert "\n\n")
    (insert text)
    (set-buffer-modified! buffer #f)
    (set-buffer-edit-mode! buffer (quote locked))
    (goto-char 0)
    (message title)))

(define (doc-key-entries)
  (let ((local (*local-keymap*)))
    (append (if local (keymap-entries local) '())
            (keymap-entries global-map))))

(define (doc-command-keys command)
  (map car
       (filter (lambda (entry) (eq? (cdr entry) command))
               (doc-key-entries))))

(define (describe-command command)
  (let ((doc (command-doc command)))
    (if (not doc)
        (message (string-append "No command: " (symbol->string command)))
        (let ((keys (doc-command-keys command)))
          (doc-show-help-text
            (symbol->string command)
            (string-append doc
                           "\n\nKeys: "
                           (if (null? keys) "(none)" (string-join keys ", "))
                           "\n\nManual: C-c h i"))))))

(define (describe-command-interactive)
  (let ((name (completing-read "Describe command: " "" (command-names))))
    (if (string=? name "")
        (message "Quit")
        (describe-command (string->symbol name)))))

(define (describe-key)
  (let* ((spec (read-from-minibuffer "Describe key: " ""))
         (key (key-sequence-string (kbd spec))))
    (if (string=? spec "")
        (message "Quit")
        (let ((command (lookup-key-exact key)))
          (if command
              (describe-command command)
              (doc-show-help-text key (string-append key " is undefined")))))))

(define (describe-bindings)
  (let ((lines
          (map (lambda (entry)
                 (let ((command (cdr entry)))
                   (string-append
                     (car entry)
                     "  "
                     (symbol->string command)
                     (let ((doc (command-doc command)))
                       (if doc (string-append "  — " doc) "")))))
               (doc-key-entries))))
    (doc-show-help-text "Key bindings" (string-join lines "\n"))))

(define (doc-string-contains? needle text)
  (let ((needle-length (string-length needle))
        (text-length (string-length text)))
    (let loop ((index 0))
      (cond
        ((> (+ index needle-length) text-length) #f)
        ((string=? (substring text index (+ index needle-length)) needle) #t)
        (else (loop (+ index 1)))))))

(define (apropos query)
  (let ((matches
          (filter
            (lambda (name)
              (let ((doc (command-doc (string->symbol name))))
                (or (doc-string-contains? query name)
                    (and doc (doc-string-contains? query doc)))))
            (command-names))))
    (doc-show-help-text
      (string-append "Apropos: " query)
      (if (null? matches) "No matches" (string-join matches "\n")))))

(define (apropos-interactive)
  (let ((query (read-from-minibuffer "Apropos: " "")))
    (if (string=? query "")
        (message "Quit")
        (apropos query))))

(define (help-for-help)
  (doc-show-help-text
    "zako help"
    (string-append
      "C-c h i   Manual\n"
      "C-c h t   Beginner tutorial\n"
      "C-c h s   Steel Scheme tutorial\n"
      "C-c h f   Describe command\n"
      "C-c h k   Describe key\n"
      "C-c h a   Apropos\n"
      "C-c h b   Key bindings\n"
      "F1        This help\n\n"
      "In the manual: n/p next/prev, u up, m menu, g goto,\n"
      "l back, RET follow link, TAB next link, q quit.\n"
      "In the tutorial: PageDown/M-n next, PageUp/M-p prev, C-c q quit.")))

;; --- keymaps -------------------------------------------------------------

(define doc-mode-map (make-keymap))
(define help-mode-map (make-keymap))
(define tutorial-mode-map (make-keymap))
(define-key tutorial-mode-map (kbd "PageDown") 'tutorial-next)
(define-key tutorial-mode-map (kbd "M-n") 'tutorial-next)
(define-key tutorial-mode-map (kbd "PageUp") 'tutorial-prev)
(define-key tutorial-mode-map (kbd "M-p") 'tutorial-prev)
(define-key tutorial-mode-map (kbd "C-c q") 'tutorial-quit)

(define-key doc-mode-map (kbd "n") 'doc-next)
(define-key doc-mode-map (kbd "p") 'doc-prev)
(define-key doc-mode-map (kbd "u") 'doc-up)
(define-key doc-mode-map (kbd "m") 'doc-menu)
(define-key doc-mode-map (kbd "g") 'doc-goto-interactive)
(define-key doc-mode-map (kbd "l") 'doc-back)
(define-key doc-mode-map (kbd "q") 'doc-quit)
(define-key doc-mode-map (kbd "s") 'isearch-forward)
(define-key doc-mode-map (kbd "e") 'doc-edit-source)
(define-key doc-mode-map (kbd "?") 'doc-help)
(define-key doc-mode-map (kbd "Enter") 'doc-follow-link)
(define-key doc-mode-map (kbd "Tab") 'doc-next-link)
(define-key doc-mode-map (kbd "S-Tab") 'doc-prev-link)

(define-key help-mode-map (kbd "q") 'doc-quit)
(define-key help-mode-map (kbd "?") 'help-for-help)

;; --- registration --------------------------------------------------------

(add-hook 'post-command-hook tutorial-clear-modified)
(register-command! 'tutorial-open "Open the beginner tutorial." tutorial-open)
(register-command! 'scheme-tutorial-open
                   "Open the Steel Scheme tutorial."
                   scheme-tutorial-open)
(register-command! 'tutorial-next "Go to the next tutorial page." tutorial-next)
(register-command! 'tutorial-prev "Go to the previous tutorial page." tutorial-prev)
(register-command! 'tutorial-quit "Close the tutorial and return." tutorial-quit)
(register-command! 'doc-open-manual "Open the zako manual." doc-open-manual)
(register-command! 'doc-next "Go to the next manual node." doc-next)
(register-command! 'doc-prev "Go to the previous manual node." doc-prev)
(register-command! 'doc-up "Go up one manual level." doc-up)
(register-command! 'doc-menu "Go to the manual menu." doc-menu)
(register-command! 'doc-goto-interactive "Go to a manual node by name." doc-goto-interactive)
(register-command! 'doc-back "Return to the previous manual node." doc-back)
(register-command! 'doc-quit "Bury the manual and return." doc-quit)
(register-command! 'doc-follow-link "Follow the link at point." doc-follow-link)
(register-command! 'doc-next-link "Move to the next link." doc-next-link)
(register-command! 'doc-prev-link "Move to the previous link." doc-prev-link)
(register-command! 'doc-edit-source "Open the Markdown source of this node." doc-edit-source)
(register-command! 'doc-help "Show manual keys." doc-help)
(register-command! 'describe-command "Describe a command." describe-command-interactive)
(register-command! 'describe-key "Describe the command bound to a key." describe-key)
(register-command! 'describe-bindings "List key bindings." describe-bindings)
(register-command! 'apropos "Find commands by name or doc." apropos-interactive)
(register-command! 'help-for-help "Show help keys." help-for-help)

(provide
  apropos describe-bindings describe-command describe-key doc-current-node doc-dir
  doc-goto-interactive doc-history doc-links doc-link-at doc-manual-buffer? doc-meta
  doc-mode doc-next doc-next-link doc-node-text doc-open doc-open-manual doc-order
  doc-prev doc-prev-link doc-quit doc-show doc-up doc-follow-link doc-edit-source
  help-for-help help-mode scheme-tutorial-open tutorial-buffer? tutorial-mode
  tutorial-next tutorial-open tutorial-prev tutorial-quit)
