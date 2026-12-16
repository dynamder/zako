;;; Windows around points in large buffers must stay outside block comments and
;;; multi-line strings.

(define (repeat-text text count)
  (if (= count 0)
      ""
      (let ((half (repeat-text text (quotient count 2))))
        (if (even? count)
            (string-append half half)
            (string-append text half half)))))

(define target-chars 321006)
(define unit "(define (f x) (+ x 1))\n")
(define prefix (repeat-text unit 131))
(define filler (repeat-text "(commented form here)\n" 1270))
(define suffix (repeat-text unit 12000))

(define (pad-right text)
  (let ((missing (- target-chars (string-length text))))
    (if (> missing 0)
        (string-append text (make-string missing #\space))
        text)))

(define (literal-source open close)
  (pad-right
   (string-append prefix open "\n" filler close "\n" suffix)))

(define comment-source (literal-source "#|" "|#"))
(define string-source (literal-source "\"" "\""))
(check "comment fixture length" target-chars (string-length comment-source))
(check "string fixture length" target-chars (string-length string-source))

(let ((buffer (get-buffer-create "large-window-comment.scm")))
  (set-buffer buffer)
  (insert comment-source)
  (scm-mode)
  (let ((state (%parse-partial-sexp buffer 20000)))
    (check "large block comment reports in-comment" #t (vector-ref state 3))
    (check "large block comment node kind" "block_comment"
           (%tree-node-kind buffer 20000)))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "large-window-string.scm")))
  (set-buffer buffer)
  (insert string-source)
  (scm-mode)
  (let ((state (%parse-partial-sexp buffer 20000)))
    (check "large multi-line string reports in-string" #t (vector-ref state 2))
    (check "large multi-line string node kind" "string"
           (%tree-node-kind buffer 20000)))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "large-window-parent.scm")))
  (set-buffer buffer)
  (insert comment-source)
  (scm-mode)
  (check "windowed parent covers the full document" (vector 0 target-chars)
         (%tree-node-parent buffer 20000))
  (kill-buffer-object buffer))

(define gap-prefix (string-append prefix (repeat-text "(commented form here)\n" 2000)))
(define adjacent-source
  (pad-right (string-append gap-prefix "\"a\"\"b\"\n" suffix)))
(define keyword-source
  (pad-right (string-append gap-prefix "#:|my keyword|\n" suffix)))

(let ((buffer (get-buffer-create "large-window-adjacent.scm")))
  (set-buffer buffer)
  (insert adjacent-source)
  (scm-mode)
  (let ((marker (string-length gap-prefix)))
    (%buffer-insert! buffer (+ marker 2) "x")
    (let ((focus (+ marker 5)))
      (let ((state (%parse-partial-sexp buffer focus)))
        (check "edit before cached start keeps string state" #t (vector-ref state 2))
        (check "edit before cached start keeps string node" "string"
               (%tree-node-kind buffer focus)))))
  (kill-buffer-object buffer))

(let ((buffer (get-buffer-create "large-window-keyword.scm")))
  (set-buffer buffer)
  (insert keyword-source)
  (scm-mode)
  (let* ((focus (+ (string-length gap-prefix) 6))
         (state (%parse-partial-sexp buffer focus)))
    (check "pipe keyword reports keyword node" "keyword"
           (%tree-node-kind buffer focus))
    (check "pipe keyword is not a string" #f (vector-ref state 2)))
  (kill-buffer-object buffer))
