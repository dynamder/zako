;;; Eval error lines point at the form, skipping whitespace and comments.

(test-start "eval-error-comment-lines")

(define (fresh-buffer name text)
  (let ((buffer (get-buffer-create name)))
    (set-buffer buffer)
    (%buffer-set-text! buffer text)
    (scm-mode)
    (goto-char 0)
    buffer))

(define (expect-eval-error-line name text expected-line)
  (let ((buffer (fresh-buffer name text)))
    (eval-buffer)
    (check name
           (string-append "Eval error at line "
                          (number->string expected-line)
                          ": car expected a list or pair, found: 1")
           (current-message))
    (kill-buffer-object buffer)))

(expect-eval-error-line "line comment is skipped"
                        "(define eval-line-a 1)\n;; comment\n(car 1)"
                        3)
(expect-eval-error-line "block comment lines are skipped"
                        "(define eval-line-b 1)\n#| block\ncomment |#\n(car 1)"
                        4)
(expect-eval-error-line "datum comment is skipped"
                        "(define eval-line-c 1)\n#;(skipped form)\n(car 1)"
                        3)

(let ((buffer (fresh-buffer "eval-region-comment" ";; lead\n(car 1)")))
  (goto-char 0)
  (set-mark-command)
  (goto-char (point-max))
  (eval-region)
  (check "region leading comment is skipped"
         "Eval error at line 2: car expected a list or pair, found: 1"
         (current-message))
  (kill-buffer-object buffer))

(check "reader still parses valid text" 42 (read (open-input-string "42")))
