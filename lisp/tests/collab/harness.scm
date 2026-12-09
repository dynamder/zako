;;; harness.scm --- assertions and key input for CLI-driven tests.
;;; Loaded by a test script that runs under `zako --load FILE`.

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

(define (check-snapshot name)
  (let ((actual (%frame-snapshot)))
    (check name
           (file-text (string-append "lisp/tests/collab/snapshots/" name ".frame"))
           actual)))

(define (reset-buffer! text)
  (set-buffer (find-buffer "*scratch*"))
  (delete-region 0 (point-max))
  (insert text)
  (goto-char 0))

(provide check check-buffer check-line check-point check-echo check-echo-prefix check-frame-row
         check-face check-cursor check-mode-line check-minibuffer check-window
         check-snapshot reset-buffer! file-text)
