;;; scm.scm --- Scheme editing mode: indentation, sexp navigation, comments
;;; and evaluation commands.
;;;
;;; The mode is `scm-mode` (label "Scheme"), matching the `.scm` convention.
;;; All heavy syntax scanning is in Rust; this file only encodes scheme-mode
;;; policy.

(require "util.scm")
(require "vars.scm")
(require "messages.scm")
(require "hooks.scm")
(require "keymap.scm")
(require "buffer.scm")
(require "virtuals.scm")
(require "files.scm")
(require "modes.scm")
(require "commands.scm")

;; --- syntax helpers ------------------------------------------------------

(define (syntax-state-at position)
  (%parse-partial-sexp (current-buffer) position))

(define (line-indent-end line)
  (let* ((bounds (line-bounds line))
         (start (car bounds))
         (end (car (cdr bounds))))
    (let loop ((position start))
      (if (and (< position end)
               (string-whitespace? (buffer-char-at position)))
          (loop (+ position 1))
          position))))

(define (line-leading-end)
  (line-indent-end (current-line-index)))

(define (line-starts-with-close?)
  (let ((character (buffer-char-at (line-leading-end))))
    (or (string=? character ")")
        (string=? character "]"))))

;; --- indentation ---------------------------------------------------------
;; A body form's continuation lines are indented two columns past the open
;; paren. Numeric specs mean "the first N arguments align with the first
;; argument; the rest are body". No spec means a normal call: align with the
;; first argument when it is on the open-paren line, otherwise open+2.

(define *scm-indent-specs*
  (list
    (cons 'define 'body)
    (cons 'define-values 'body)
    (cons 'define-syntax 'body)
    (cons 'define-record-type 'body)
    (cons 'define-struct 'body)
    (cons 'lambda 'body)
    (cons 'named-lambda 'body)
    (cons 'let 'body)
    (cons 'let* 'body)
    (cons 'letrec 'body)
    (cons 'letrec* 'body)
    (cons 'let-values 'body)
    (cons 'let*-values 'body)
    (cons 'let-syntax 'body)
    (cons 'letrec-syntax 'body)
    (cons 'begin 'body)
    (cons 'parameterize 'body)
    (cons 'dynamic-wind 'body)
    (cons 'with-handler 'body)
    (cons 'guard 'body)
    (cons 'syntax-rules 'body)
    (cons 'syntax-case 'body)
    (cons 'call-with-output-file 'body)
    (cons 'call-with-input-file 'body)
    (cons 'with-output-to-file 'body)
    (cons 'with-input-from-file 'body)
    (cons 'call-with-port 'body)
    (cons 'if 2)
    (cons 'when 1)
    (cons 'unless 1)
    (cons 'case 1)
    (cons 'do 2)
    (cons 'receive 1)))

;; The policy table stays here; `%tree-indent-context` only reports generic
;; facts about the enclosing branch node (columns, head text, completed args).
(define (scm-literal-at-line-start?)
  (let ((state (%parse-partial-sexp (current-buffer) (beginning-of-line-position))))
    (or (vector-ref state 2) (vector-ref state 3))))

(define (scm-indent-column)
  ;; A line that begins inside a string or comment is never re-indented. The
  ;; tree context cannot see this for text after an unclosed quote, so ask the
  ;; parser first.
  (if (scm-literal-at-line-start?)
      #f
      (let ((context (%tree-indent-context (current-buffer) (beginning-of-line-position))))
        (cond
          ((= (vector-length context) 0) 0)
          ((vector-ref context 5) #f)
          (else
           (let ((open-col (vector-ref context 0))
                 (first-arg-col (vector-ref context 1))
                 (head (vector-ref context 2))
                 (arg-index (vector-ref context 3))
                 (head-is-branch (vector-ref context 4)))
             (cond
               ((< open-col 0) 0)
               ((line-starts-with-close?) open-col)
               (else
                (let ((spec (if (string=? head "")
                                #f
                                (assq (string->symbol head) *scm-indent-specs*))))
                  (cond
                    ((and spec (eq? (cdr spec) 'body))
                     (+ open-col 2))
                    ((and spec (number? (cdr spec)))
                     (if (< arg-index (cdr spec))
                         (if (>= first-arg-col 0) first-arg-col (+ open-col 2))
                         (+ open-col 2)))
                    (head-is-branch
                     (if (>= first-arg-col 0) first-arg-col (+ open-col 1)))
                    (else
                     (if (>= first-arg-col 0) first-arg-col (+ open-col 2)))))))))))))

(define (scm-indent-line)
  (let ((buffer (current-buffer)))
    (if (not (eq? (point-region buffer) #f))
        #f
        (let ((column (scm-indent-column)))
          (if column
              (let* ((line (current-line-index))
                     (bounds (line-bounds line))
                     (bol (car bounds))
                     (old-first (line-leading-end))
                     (old-point (point))
                     (delta (- column (- old-first bol))))
                (delete-region-in buffer bol old-first #f)
                (goto-char bol)
                (insert-region buffer bol (make-string column #\space) #f)
                (goto-char (if (>= old-point old-first)
                               (+ old-point delta)
                               (+ bol column))))
              #f)))))

(define (indent-region)
  (let ((bounds (region)))
    (if (not bounds)
        (message "No region")
        (begin
          (ensure-writable (current-buffer))
          (let* ((start (car bounds))
                 (end (car (cdr bounds)))
                 (first (char-line start))
                 (last (char-line end)))
            (let loop ((line first))
              (if (<= line last)
                  (begin
                    (goto-char (car (line-bounds line)))
                    (scm-indent-line)
                    (loop (+ line 1)))
                  (message "Indented region"))))))))

; --- sexp and defun navigation ------------------------------------------

(define (forward-sexp)
  (let ((position (%scan-sexps (current-buffer) (point) 1)))
    (if (< position 0)
        (message "No next sexp")
        (goto-char position))))

(define (backward-sexp)
  (let ((position (%scan-sexps (current-buffer) (point) -1)))
    (if (< position 0)
        (message "No previous sexp")
        (goto-char position))))

(define (mark-sexp)
  (let ((start (point))
        (end (%scan-sexps (current-buffer) (point) 1)))
    (if (< end 0)
        (message "No sexp")
        (begin
          (%set-buffer-mark! (current-buffer) start)
          (goto-char end)
          (message "Mark set")))))

(define (kill-span-plan buffer row source-start source-end display-start display-end)
  (let* ((id (vector-ref row 0))
         (range (virtual-source-range buffer id))
         (span-source-start (vector-ref range 0))
         (span-source-end (vector-ref range 1)))
    (if (< span-source-start span-source-end)
        (cond
          ((or (>= span-source-start source-end)
               (<= span-source-end source-start))
           (cons id 'keep))
          ((and (<= source-start span-source-start)
                (<= span-source-end source-end))
           (cons id 'remove))
          (else (cons id 'partial)))
        (let ((span-start (vector-ref row 1))
              (span-end (vector-ref row 2)))
          (if (and (number? display-end)
                   (< span-start display-end)
                   (< display-start span-end))
              (if (and (<= display-start span-start)
                       (<= span-end display-end))
                  (cons id 'remove)
                  (cons id 'partial))
              (cons id 'keep))))))

(define (kill-sexp)
  (let* ((buffer (current-buffer))
         (start (point)))
    (cond
      ((point-region buffer)
       (error "not in real text"))
      ((not (buffer-source-writable? buffer))
       (message (buffer-protection-message buffer)))
      (else
       (let ((source-start (source-pos buffer start)))
         (if (not (number? source-start))
             (message "Cannot kill virtual text")
             (let ((source-end (%source-scan-sexps buffer source-start 1)))
               (if (or (< source-end 0) (<= source-end source-start))
                   (message "No sexp")
                   (let* ((source (source-text buffer))
                          (display-end (display-pos buffer source-end))
                          (rows (vector->list (virtual-spans buffer)))
                          (plans
                           (map (lambda (row)
                                  (kill-span-plan buffer row
                                                  source-start source-end
                                                  start display-end))
                                rows)))
                     (if (find-first (lambda (plan) (eq? (cdr plan) 'partial))
                                     plans)
                         (message "Cannot kill partially hidden sexp")
                         (begin
                           (for-each (lambda (plan)
                                       (if (eq? (cdr plan) 'remove)
                                           (virtual-remove buffer (car plan))
                                           #f))
                                     plans)
                           (let ((new-end (display-pos buffer source-end)))
                             (if (number? new-end)
                                 (begin
                                   (kill-text (substring source
                                                         source-start
                                                         source-end)
                                              'forward)
                                   (delete-region-exact-in buffer start new-end #f)
                                   (message "Killed sexp"))
                                 (message "Cannot kill virtual text"))))))))))))))

(define (defun-bounds-at-point)
  (let ((bounds (%defun-bounds (current-buffer) (point))))
    (if (< (vector-length bounds) 2) #f bounds)))

(define (beginning-of-defun)
  (let ((bounds (defun-bounds-at-point)))
    (if bounds
        (goto-char (vector-ref bounds 0))
        (message "No defun at point"))))

(define (end-of-defun)
  (let ((bounds (defun-bounds-at-point)))
    (if bounds
        (goto-char (vector-ref bounds 1))
        (message "No defun at point"))))

(define (mark-defun)
  (let ((bounds (defun-bounds-at-point)))
    (if bounds
        (begin
          (%set-buffer-mark! (current-buffer) (vector-ref bounds 0))
          (goto-char (vector-ref bounds 1))
          (message "Mark set"))
        (message "No defun at point"))))

(define (check-parens)
  (let ((result (%check-parens (current-buffer))))
    (if (vector-ref result 0)
        (message "Parens balance")
        (let ((position (vector-ref result 1)))
          (goto-char position)
          (error-message
           (string-append "Unbalanced paren at line "
                          (number->string (line-number-at-pos position))))))))

(define (paren-character? position)
  (let ((character (buffer-char-at position)))
    (or (string=? character "(")
        (string=? character ")")
        (string=? character "[")
        (string=? character "]"))))

(define (match-paren)
  (let ((match
         (let loop ((position (point)))
           (cond
             ((>= position (point-max)) -1)
             ((paren-character? position)
              (let ((state (syntax-state-at position)))
                (if (or (vector-ref state 2) (vector-ref state 3))
                    (loop (+ position 1))
                    (%matching-paren (current-buffer) position))))
             (else (loop (+ position 1)))))))
    (if (< match 0)
        (message "No matching paren")
        (goto-char match))))

;; --- comments ------------------------------------------------------------

(define (line-blank? line)
  (let* ((bounds (line-bounds line))
         (end (car (cdr bounds))))
    (>= (line-indent-end line) end)))

(define (line-has-comment? line)
  (let* ((start (line-indent-end line))
         (bounds (line-bounds line))
         (end (car (cdr bounds)))
         (prefix (comment-start)))
    (and (< start end)
         (<= (+ start (string-length prefix)) end)
         (string=? prefix
                   (buffer-substring start (+ start (string-length prefix)))))))

(define (comment-line-range)
  (let ((bounds (region)))
    (if bounds
        (list (char-line (car bounds))
              (char-line (car (cdr bounds))))
        (let ((line (current-line-index)))
          (list line line)))))

(define (lines-all-commented? first last)
  (let loop ((line first) (seen #f))
    (cond
      ((> line last) seen)
      ((line-blank? line) (loop (+ line 1) seen))
      ((line-has-comment? line) (loop (+ line 1) #t))
      (else #f))))

(define (comment-line! line)
  (if (line-blank? line)
      #f
      (begin
        (goto-char (line-indent-end line))
        (insert (string-append (comment-start) " "))
        #t)))

(define (uncomment-line! line)
  (if (or (line-blank? line) (not (line-has-comment? line)))
      #f
      (let ((position (line-indent-end line))
            (length (string-length (comment-start))))
        (delete-region position (+ position length))
        (if (string=? (buffer-char-at position) " ")
            (delete-region position (+ position 1))
            #f))))

(define (comment-dwim)
  (ensure-writable (current-buffer))
  (let* ((range (comment-line-range))
         (first (car range))
         (last (car (cdr range)))
         (commented (lines-all-commented? first last)))
    (let loop ((line first))
      (if (<= line last)
          (begin
            (if commented
                (uncomment-line! line)
                (comment-line! line))
            (loop (+ line 1)))
          #f))
    (message (if commented "Uncommented" "Commented"))))

;; --- evaluation ----------------------------------------------------------

(define (source-range start end)
  (let* ((buffer (current-buffer))
         (source-start (source-pos buffer start))
         (source-end (source-pos buffer end)))
    (if (and (number? source-start)
             (number? source-end)
             (<= source-start source-end))
        (cons source-start source-end)
        #f)))

(define (source-line-number source position)
  (let loop ((index 0) (line 1))
    (if (or (>= index position) (>= index (string-length source)))
        line
        (loop (+ index 1)
              (if (char=? (string-ref source index) #\newline)
                  (+ line 1)
                  line)))))

(define (source-whitespace-at? source position)
  (let ((character (string-ref source position)))
    (or (char=? character #\space)
        (char=? character #\tab)
        (char=? character #\newline)
        (char=? character #\return))))

(define (source-form-line source start end)
  (let ((form-start (%source-form-start (current-buffer) start)))
    (if (and (number? form-start)
             (>= form-start 0)
             (<= form-start end))
        (source-line-number source form-start)
        (let loop ((position start)
                   (line (source-line-number source start)))
          (if (or (>= position end)
                  (not (source-whitespace-at? source position)))
              line
              (loop (+ position 1)
                    (if (char=? (string-ref source position) #\newline)
                        (+ line 1)
                        line)))))))

(define (scm-eval-text text line)
  (with-handler
    (lambda (error)
      (error-message
       (string-append "Eval error at line "
                      (number->string line)
                      ": "
                      (value->string error)))
      #f)
    (let ((value (eval-string text)))
      (message (string-append "=> " (value->string value)))
      (list value))))

(define (scm-eval-source source start end)
  (if (and (number? start)
           (number? end)
           (<= 0 start end (string-length source)))
      (scm-eval-text (substring source start end)
                     (source-form-line source start end))
      (begin
        (error-message "Cannot evaluate virtual text")
        #f)))

(define (incomplete-form-at-end?)
  (let ((state (syntax-state-at (point-max))))
    (or (> (vector-ref state 0) 0)
        (vector-ref state 2)
        (vector-ref state 8))))

(define (eval-defun)
  (let ((bounds (%defun-source-bounds (current-buffer) (point))))
    (if (< (vector-length bounds) 2)
        (message "No defun at point")
        (scm-eval-source
         (source-text (current-buffer))
         (vector-ref bounds 0)
         (vector-ref bounds 1)))))

(define (eval-region)
  (let ((bounds (region)))
    (if (not bounds)
        (message "No region")
        (let ((range (source-range (car bounds) (car (cdr bounds)))))
          (if (not range)
              (error-message "Cannot evaluate virtual text")
              (let ((source (source-text (current-buffer)))
                    (start (car range))
                    (end (cdr range)))
                (let loop ((position start) (count 0))
                  (let ((next (%source-scan-sexps (current-buffer) position 1)))
                    (cond
                      ((and (>= next 0) (<= next end))
                       (if (scm-eval-source source position next)
                           (loop next (+ count 1))
                           #f))
                      ((or (and (>= next 0)
                                (let ((form-start
                                       (%source-form-start (current-buffer)
                                                           position)))
                                  (and (number? form-start)
                                       (>= form-start 0)
                                       (< form-start end))))
                           (%source-incomplete (current-buffer) position end))
                       (scm-eval-source source position end))
                      (else
                       (message (string-append "Evaluated "
                                               (number->string count)
                                               " form(s)"))))))))))))

(define (eval-buffer)
  (let ((source (source-text (current-buffer))))
    (let loop ((position 0) (count 0))
      (let ((next (%source-scan-sexps (current-buffer) position 1)))
        (cond
          ((>= next 0)
           (if (scm-eval-source source position next)
               (loop next (+ count 1))
               #f))
          ((incomplete-form-at-end?)
           (scm-eval-source source position (string-length source)))
          (else
           (message (string-append "Evaluated "
                                   (number->string count)
                                   " form(s)"))))))))

(define (load-current-file)
  (let ((file (buffer-file-name (current-buffer))))
    (if file
        (load-scheme-file file)
        (message "Buffer is not visiting a file"))))

;; --- mode map ------------------------------------------------------------

(define scm-mode-map (make-keymap))

(define-key scm-mode-map (kbd "C-j") 'newline-and-indent)
(define-key scm-mode-map (kbd "M-;") 'comment-dwim)

(define-key scm-mode-map (kbd "C-M-f") 'forward-sexp)
(define-key scm-mode-map (kbd "C-M-b") 'backward-sexp)
(define-key scm-mode-map (kbd "C-M-k") 'kill-sexp)
(define-key scm-mode-map (kbd "C-M-a") 'beginning-of-defun)
(define-key scm-mode-map (kbd "C-M-e") 'end-of-defun)
(define-key scm-mode-map (kbd "C-M-h") 'mark-defun)
(define-key scm-mode-map (kbd "C-M-SPC") 'mark-sexp)
(define-key scm-mode-map (kbd "C-M-n") 'forward-node)
(define-key scm-mode-map (kbd "C-M-p") 'backward-node)
(define-key scm-mode-map (kbd "C-M-u") 'up-node)
(define-key scm-mode-map (kbd "C-M-x") 'eval-defun)

(define-key scm-mode-map (kbd "C-c C-e") 'eval-defun)
(define-key scm-mode-map (kbd "C-c C-r") 'eval-region)
(define-key scm-mode-map (kbd "C-c C-b") 'eval-buffer)
(define-key scm-mode-map (kbd "C-c C-l") 'load-current-file)
(define-key scm-mode-map (kbd "C-c C-k") 'check-parens)
(define-key scm-mode-map (kbd "C-c C-p") 'match-paren)
(define-key scm-mode-map (kbd "C-c C-i") 'indent-region)
(define-key scm-mode-map (kbd "C-c C-t") 'mark-textobject)
(define-key scm-mode-map (kbd "C-c C-s") 'mark-symbol)
(define-key scm-mode-map (kbd "C-c C-f") 'fold-toggle)
(define-key scm-mode-map (kbd "C-c C-h") 'lsp-hover)
(define-key scm-mode-map (kbd "C-c C-d") 'lsp-show-diagnostics)

;; --- registration and mode hook -----------------------------------------

(register-command! 'forward-sexp "Move over the next sexp." forward-sexp)
(register-command! 'backward-sexp "Move over the previous sexp." backward-sexp)
(register-command! 'mark-sexp "Set mark after the next sexp." mark-sexp)
(register-command! 'forward-node "Move over the next syntax node." forward-node)
(register-command! 'backward-node "Move before the previous syntax node." backward-node)
(register-command! 'up-node "Move to the start of the enclosing node." up-node)
(register-command! 'mark-node "Mark the syntax node at point." mark-node)
(register-command! 'describe-node "Show the node kind and range at point." describe-node)
(register-command! 'kill-sexp "Kill the next sexp." kill-sexp)
(register-command! 'beginning-of-defun "Move to the start of the defun." beginning-of-defun)
(register-command! 'end-of-defun "Move to the end of the defun." end-of-defun)
(register-command! 'mark-defun "Mark the current defun." mark-defun)
(register-command! 'comment-dwim "Comment or uncomment the line/region." comment-dwim)
(register-command! 'eval-defun "Evaluate the defun at point." eval-defun)
(register-command! 'eval-region "Evaluate the active region." eval-region)
(register-command! 'eval-buffer "Evaluate the whole buffer." eval-buffer)
(register-command! 'load-current-file "Load the file visited by this buffer." load-current-file)
(register-command! 'check-parens "Report unbalanced delimiters." check-parens)
(register-command! 'match-paren "Jump to the matching delimiter." match-paren)
(register-command! 'indent-region "Indent every line in the region." indent-region)

(define (scm-mode-setup)
  (use-local-map scm-mode-map)
  (setq-local indent-line-function scm-indent-line)
  (electric-pair-mode 1)
  (electric-indent-mode 1))

(add-hook 'scm-mode-hook scm-mode-setup)

(provide
  backward-sexp beginning-of-defun check-parens comment-dwim end-of-defun
  eval-buffer eval-defun eval-region mark-defun
  forward-sexp indent-region kill-sexp load-current-file match-paren
  scm-indent-line)
