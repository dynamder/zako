;;; core-test.scm --- headless smoke tests for the Scheme core.
;;; Run with: target/debug/zako.exe --batch lisp/tests/core-test.scm

(set-box! *lsp-auto-start* #f)
(run-hooks 'after-init-hook)

(define *checks* 0)

(define (check name expected actual)
  (set! *checks* (+ *checks* 1))
  (if (equal? expected actual)
      #t
      (error (string-append name
                            ": expected " (value->string expected)
                            ", got " (value->string actual)))))

(define (check-true name value)
  (check name #t (if value #t #f)))

;; --- basic editing ---------------------------------------------------------

(set-buffer (find-buffer "*scratch*"))
(insert "hello")
(check "insert text" "hello" (buffer-text (current-buffer)))
(check "point after insert" 5 (point))

(goto-char 0)
(insert "> ")
(check "insert at start" "> hello" (buffer-text (current-buffer)))

(delete-region 0 2)
(check "delete region" "hello" (buffer-text (current-buffer)))

(goto-char 5)
(newline)
(insert "world")
(check "newline + insert" "hello\nworld" (buffer-text (current-buffer)))

;; --- grapheme editing -----------------------------------------------------

(let ((buffer (get-buffer-create "grapheme-test")))
  (set-buffer buffer)
  (insert "e\u{301}x")
  (goto-char 2)
  (delete-backward-char)
  (check "combining cluster deleted" "x" (buffer-text buffer))
  (kill-buffer-object buffer))

;; --- undo / redo ----------------------------------------------------------

(let ((buffer (get-buffer-create "undo-test")))
  (set-buffer buffer)
  (insert "abc")
  (undo-boundary)
  (insert "def")
  (undo)
  (check "undo second group" "abc" (buffer-text buffer))
  (undo)
  (check "undo first group" "" (buffer-text buffer))
  (redo)
  (check "redo first group" "abc" (buffer-text buffer))
  (kill-buffer-object buffer))

;; --- buffer-local variables ----------------------------------------------

(set-buffer (find-buffer "*scratch*"))
(setq-local comment-start ";;")
(check "buffer-local write" ";;" (comment-start))
(with-buffer-locals (comment-start)
  (check "with-buffer-locals read" ";;" comment-start))

;; --- minor modes ---------------------------------------------------------

(define-minor-mode demo-minor-mode "Demo")
(demo-minor-mode)
(check "minor mode enabled" #t (minor-mode-enabled? 'demo-minor-mode))
(demo-minor-mode)
(check "minor mode disabled" #f (minor-mode-enabled? 'demo-minor-mode))

;; --- keymap --------------------------------------------------------------

(check "keymap lookup" 'save-buffer (lookup-key-exact "C-x C-s"))
(check "undo key" 'undo (lookup-key-exact "C-x u"))
(check "redo key" 'redo (lookup-key-exact "C-x U"))
(check "undo and redo chords differ" #t
       (not (equal? (kbd "C-x u") (kbd "C-x U"))))
(check "C-/ stays unbound" #f (lookup-key-exact "C-/"))
(check "C-_ stays unbound" #f (lookup-key-exact "C-_"))

;; Every default binding must point at a registered command.
(for-each
  (lambda (entry)
    (if (command-lookup (cdr entry))
        #t
        (error (string-append "unbound key command "
                              (car entry) " -> " (value->string (cdr entry))))))
  (keymap-entries global-map))
(check-true "prefix detection" (key-prefix? "C-x"))
(check "kbd parse" '("C-x" "C-f") (kbd "C-x C-f"))

;; --- commands ------------------------------------------------------------

(let ((buffer (get-buffer-create "command-test")))
  (set-buffer buffer)
  (insert "line")
  (run-command 'move-beginning-of-line)
  (check "command moves point" 0 (point))
  (run-command 'move-end-of-line)
  (check "command end of line" 4 (point))
  (kill-buffer-object buffer))

;; --- windows -------------------------------------------------------------

(let ((before (length (window-list)))
      (first (selected-window)))
  (split-window-below)
  (check "split adds window" (+ before 1) (length (window-list)))
  (check-true "split selects new window" (not (equal? first (selected-window))))
  (other-window)
  (check "other window selected" first (selected-window))
  (delete-window)
  (check "delete window" before (length (window-list))))

;; --- files ---------------------------------------------------------------

(check "make test-work directory" #t (make-directory "target/test-work"))

(let ((path "target/test-work/batch-file.txt"))
  (let ((buffer (visit-file path)))
    (set-buffer buffer)
    (delete-region 0 (point-max))
    (insert "first line\n")
    (save-current-buffer)
    (let ((text (buffer-text buffer)))
      (check "file content written" "first line\n" text))
    (kill-buffer-object buffer))
  (let ((buffer (visit-file path)))
    (set-buffer buffer)
    (check "file reopened" "first line\n" (buffer-text buffer))
    (kill-buffer-object buffer)))

;; --- eval-last-sexp ------------------------------------------------------

(set-buffer (find-buffer "*scratch*"))
(goto-char (point-max))
(insert "\n(+ 40 2)")
(eval-last-sexp)
(check "eval-last-sexp message" "=> 42" (current-message))

;; --- define-command via eval ---------------------------------------------

(eval (read (open-input-string
  "(define-command batch-hello \"say hello\" (message \"hello from command\"))")))
(check-true "define-command registers" (command-lookup 'batch-hello))
(run-command 'batch-hello)
(check "define-command runs" "hello from command" (current-message))

;; --- load-file hot reload ------------------------------------------------

(let ((path (expand-file-name "target/test-work/hotreload.scm")))
  (let ((buffer (get-buffer-create "hotreload-test")))
    (set-buffer buffer)
    (insert "(define hot-value 1)")
    (save-buffer-to-file path)
    (load path)
    (check "load defines value" 1 (eval 'hot-value))
    (delete-region 0 (point-max))
    (insert "(define hot-value 2)")
    (save-buffer-to-file path)
    (load path)
    (check "reload updates value" 2 (eval 'hot-value))
    (kill-buffer-object buffer)))

;; --- with-handler --------------------------------------------------------

(check "with-handler catches" 'caught
       (with-handler (lambda (error) 'caught) (error "boom")))

(check "with-handler value" 7
       (with-handler (lambda (error) 0) (+ 3 4)))

;; --- faces and overlays ----------------------------------------------------

(check-true "define-face returns a user id"
            (>= (%define-face "accent" "red" "default" #t #f #f #f) 7))
(check "face-id is stable" (%face-id "accent") (%define-face "accent" "red" "default" #t #f #f #f))

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "abcdef")
(let ((id (%overlay-add (current-buffer) 1 4 "accent")))
  (check-true "overlay-add returns an id" (>= id 0))
  (%overlay-clear (current-buffer))
  (%redisplay))

(let ((id (%overlay-add (current-buffer) 1 4 "accent")))
  (check-true "overlay-remove deletes by id" (%overlay-remove (current-buffer) id))
  (check "overlay-remove is idempotent" #f (%overlay-remove (current-buffer) id)))

;; --- literal search --------------------------------------------------------

(set-buffer (find-buffer "*scratch*"))
(delete-region 0 (point-max))
(insert "你好 abc 你好")
(check "search-forward finds wide text"
       (vector 7 9)
       (%buffer-search-forward (current-buffer) 1 "你好" #t))
(check "search-backward finds wide text"
       (vector 0 2)
       (%buffer-search-backward (current-buffer) 8 "你好" #t))
(check "search misses" (vector) (%buffer-search-forward (current-buffer) 0 "zzz" #t))
(check "search ignores empty query"
       (vector)
       (%buffer-search-forward (current-buffer) 0 "" #t))

(%set-window-buffer! (selected-window) (current-buffer))
(let ((range (%window-visible-range (selected-window))))
  (check "visible-range has two ends" 2 (vector-length range))
  (check "visible-range starts at the first line" 0 (vector-ref range 0))
  (check-true "visible-range covers the buffer"
              (>= (vector-ref range 1) (buffer-size (current-buffer)))))

(check "search-all returns every match in range"
       (vector (vector 0 2) (vector 7 9))
       (%buffer-search-all (current-buffer) 0 9 "你好" #t 100))
(check "search-all clips to its range"
       (vector (vector 7 9))
       (%buffer-search-all (current-buffer) 3 9 "你好" #t 100))
(check "search-all respects the limit"
       (vector (vector 0 2))
       (%buffer-search-all (current-buffer) 0 9 "你好" #t 1))
(check "regexp search-all skips zero-width matches"
       (vector)
       (%buffer-search-regexp-all (current-buffer) 0 9 "(?m)^" #t 100))

;; --- language profiles -----------------------------------------------------

;; Canary: a second profile on an existing grammar, with an inline query. No
;; Rust change is needed for the profile, query execution or capture mapping.
(define-language "canary" "canary" "scheme" '("canary")
  '(("highlights" . "((symbol) @keyword)")
    ("injections" . "((list (symbol) @injection.language) @injection.content)"))
  '(("keyword" . "keyword"))
  '())

(check "language alias" "canary-alias"
       (define-language-alias "canary-alias" "canary"))

(let ((buffer (get-buffer-create "canary.canary")))
  (set-buffer buffer)
  (insert "(hello world)")
  (%set-buffer-language! buffer "canary")
  (check "canary profile" "canary" (%language-id buffer))
  (let ((matches (%query-run buffer "highlights" "" -1 -1)))
    (check-true "canary query matches" (> (vector-length matches) 0))
    (check "canary capture name"
           "keyword"
           (vector-ref (vector-ref (vector-ref (vector-ref matches 0) 1) 0) 0)))
  (let ((injections (%injections buffer)))
    (check-true "canary injection fact" (> (vector-length injections) 0))
    (check "canary injection language"
           "hello"
           (vector-ref (vector-ref injections 0) 0))))

(define-language "heir" "heir" "scheme" '("heir")
  '(("highlights" . "; inherits: canary\n((list) @function)"))
  '()
  '())

(let ((buffer (get-buffer-create "heir.heir")))
  (set-buffer buffer)
  (insert "(hello world)")
  (%set-buffer-language! buffer "heir")
  (check "inherited query keeps parent matches"
         3
         (vector-length (%query-run buffer "highlights" "" -1 -1))))

(define-language "broken" "broken" "scheme" '("broken")
  '(("highlights" . "((symbol"))
  '()
  '())

(let ((buffer (get-buffer-create "broken.broken")))
  (set-buffer buffer)
  (insert "(x)")
  (%set-buffer-language! buffer "broken")
  (with-handler (lambda (error) #t)
                (%query-run buffer "highlights" "" -1 -1))
  (check-true "broken query is visible in health"
              (> (vector-length (%language-health)) 0)))

;; --- injected language highlighting ---------------------------------------

(define-language "host" "host" "scheme" '("host")
  '(("highlights" . "(quote) @constant")
    ("injections" . "((quote (list) @injection.content) (#set! injection.language \"scheme\"))"))
  '(("constant" . "constant"))
  '())

(let ((buffer (get-buffer-create "inject.host")))
  (set-buffer buffer)
  (insert "'(+ 1 2)")
  (%set-buffer-language! buffer "host")
  (%redisplay)
  (check "injected child highlight" "operator" (%frame-face 1 3)))

;; --- typed consumers -------------------------------------------------------

(let ((buffer (get-buffer-create "consumers.scm")))
  (set-buffer buffer)
  (insert "(define (f x)\n  (+ x 1))\n")
  (%set-buffer-language! buffer "scheme")
  (check-true "fold consumer" (> (vector-length (%folds buffer)) 0))
  (check-true "textobject names" (> (length (textobject-names)) 0))
  (check-true "symbol consumer" (> (vector-length (%symbols buffer)) 0))
  (let ((symbol (%symbol-at buffer 1)))
    (check "symbol at point" "f" (vector-ref symbol 0)))
  (let ((range (%textobject-at buffer 1 "list" #f)))
    (check "text object range" 2 (vector-length range)))
  (let ((range (%textobject-at buffer 1 "list" #t)))
    (check "inner falls back to outer" 2 (vector-length range)))
  (goto-char 1)
  (mark-symbol)
  (check "mark-symbol sets mark" 0 (mark))
  (check "mark-symbol moves point" 24 (point)))

;; --- async events ----------------------------------------------------------

(let ((seen ""))
  (on-async 'ping (lambda (payload) (set! seen payload)))
  (dispatch-async! "ping" "42")
  (check "async handler runs" "42" seen))

(off-async 'ping)
(dispatch-async! "ping" "ignored")
(check "unhandled async reports" "Unhandled async event: ping" (current-message))

;; --- tasks -----------------------------------------------------------------

(let ((result (%task-await (%task-spawn-sleep 1))))
  (check "task kind" "sleep" (vector-ref result 0))
  (check "task status" "ok" (vector-ref result 1)))

;; --- summary -------------------------------------------------------------

(message (string-append "core tests passed: " (number->string *checks*) " checks"))
