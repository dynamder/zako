;;; harness.scm --- assertions and key input for CLI-driven tests.
;;; Loaded by a test script that runs under `zako --load FILE`.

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

(define (check-buffer name text)
  (check name text (buffer-text (current-buffer))))

(define (check-line name index text)
  (check name text (%buffer-line-text (current-buffer) (- index 1))))

(define (check-point name line col)
  (let ((buffer (current-buffer))
        (position (point)))
    (check name
           (list line col)
           (list (+ 1 (%buffer-char-line buffer position))
                 (+ 1 (%buffer-char-col buffer position))))))

(define (check-echo name text)
  (check name text (current-message)))

(define (check-echo-prefix name prefix)
  (check name #t (string-prefix? prefix (current-message))))

(define (check-frame-row name row text)
  (check name text (%frame-row row)))

(define (check-face name row col face)
  (check name face (%frame-face row col)))

(define (check-cursor name col row)
  (let ((cursor (%frame-cursor)))
    (check name
           (list col row)
           (if cursor
               (list (vector-ref cursor 0) (vector-ref cursor 1))
               #f))))

(define (check-mode-line name text)
  (refresh-modelines)
  (check name text (%window-modeline (selected-window))))

(define (check-window name index x y width height buffer selected)
  (let* ((windows (window-list))
         (window (list-ref windows (- index 1)))
         (rect (%window-rect window)))
    (check name
           (list x y width height buffer selected)
           (list (+ 1 (vector-ref rect 0))
                 (+ 1 (vector-ref rect 1))
                 (vector-ref rect 2)
                 (vector-ref rect 3)
                 (buffer-name (window-buffer window))
                 (if (= window (selected-window)) "selected" "unselected")))))

(define (check-minibuffer name text)
  (let ((state (%minibuffer-state)))
    (check name
           text
           (if state
               (string-append (vector-ref state 0) (vector-ref state 1))
               ""))))

(define (file-text path)
  (let ((previous (current-buffer))
        (buffer (get-buffer-create " *file-check*")))
    (set-buffer buffer)
    (delete-region 0 (point-max))
    (insert-file-contents path)
    (let ((text (buffer-text buffer)))
      (kill-buffer-object buffer)
      (set-buffer previous)
      text)))

(define (test-start id)
  (display (string-append "TEST " id " START\n")))

(define (test-dir name)
  (let ((path (string-append "target/tests/" name "/")))
    (%make-directory path)
    path))

(define (test-write path text)
  (let ((previous (current-buffer))
        (buffer (get-buffer-create " *test-write*")))
    (set-buffer buffer)
    (delete-region 0 (point-max))
    (insert text)
    (%buffer-save-as! buffer (expand-file-name path))
    (set-buffer previous)
    #t))

(define (test-python)
  (let ((value (%getenv "ZAKO_TEST_PYTHON")))
    (if (string=? value "") "python" value)))

(define (test-outside-path) (%getenv "ZAKO_TEST_SECRET_PATH"))

(define (test-outside-text) (%getenv "ZAKO_TEST_SECRET_TEXT"))

(define (test-lsp-spec id mode log args)
  (define-language id "scheme" "scheme" (list "txt") '() '()
    (list (vector id
                  (test-python)
                  (append (list "lisp/tests/fixtures/hostile-lsp.py" mode log) args)
                  "scheme" #t 1500 "null" "null"))))

(define (test-lsp-start id mode log args)
  (test-lsp-spec id mode log args)
  (with-handler (lambda (error) (string-append "ERR " (value->string error)))
                (%lsp-start (current-buffer))))

(define (test-wait ms)
  (let loop ((left ms))
    (if (> left 0)
        (begin (%sleep-ms 20) (%redisplay) (loop (- left 20)))
        #t)))

(define (test-log-text path)
  (if (file-exists? path) (file-text path) ""))

(define (test-count-buffers-with-suffix suffix)
  (let loop ((buffers (buffer-list)) (count 0))
    (if (null? buffers)
        count
        (let ((file (%buffer-file-name (car buffers))))
          (loop (cdr buffers)
                (if (string-suffix? suffix file) (+ count 1) count))))))

(define (check-snapshot name)
  (let ((actual (%frame-snapshot)))
    (check name
           (file-text (string-append "lisp/tests/snapshots/" name ".frame"))
           actual)))

(define (reset-buffer! text)
  (set-buffer (find-buffer "*scratch*"))
  (delete-region 0 (point-max))
  (insert text)
  (goto-char 0))

(provide check check-buffer check-line check-point check-echo check-echo-prefix check-frame-row
         check-face check-cursor check-mode-line check-minibuffer check-window
         check-snapshot reset-buffer! file-text
         test-start test-dir test-write test-python test-outside-path test-outside-text
         test-lsp-spec test-lsp-start test-wait test-log-text
         test-count-buffers-with-suffix)
