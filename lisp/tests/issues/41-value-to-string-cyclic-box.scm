;;; IGNORED: run by crates/zako/tests/issues_native.rs.
;;; Regression for #41: %value->string must handle cyclic, shared and deep boxes

(test-start "value-to-string-cyclic-box")

(define cyclic (box #f))
(set-box! cyclic cyclic)
(define rendered (%value->string cyclic))
(check "cyclic value renders a cycle marker"
       #t
       (string-contains? (string-downcase rendered) "cycle"))
(check "the cycle marker keeps surrounding values"
       #t
       (let ((wrapped (%value->string (list 'keep cyclic))))
         (and (string-contains? wrapped "keep")
              (string-contains? (string-downcase wrapped) "cycle"))))
(check "the session survives formatting a cyclic value"
       42
       (read (open-input-string "42")))

(define shared (box 7))
(define repeated (%value->string (list shared shared)))
(check "a repeated box stringifies without panicking" #t (string? repeated))
(check "a repeated box keeps its value" #t (string-contains? repeated "7"))
(check "a repeated box is not reported as a cycle"
       #f
       (string-contains? (string-downcase repeated) "cycle"))

(define (build-boxes n acc)
  (if (= n 0) acc (build-boxes (- n 1) (box acc))))
(define deep-text (%value->string (build-boxes 20000 '())))
(check "a deep box chain stringifies" #t (string? deep-text))
(check "a deep box chain is bounded" #t (< (string-length deep-text) 4096))

(define (grow-list n x)
  (if (= n 0) x (grow-list (- n 1) (list x x))))
(define (grow-vector n x)
  (if (= n 0) x (grow-vector (- n 1) (immutable-vector x x))))

(define list-start (%now-ms))
(define list-text (%value->string (list (grow-list 26 (list 1)) (vector 1))))
(define list-elapsed (- (%now-ms) list-start))
(check "shared lists format linearly with a mutable sibling"
       #t
       (< list-elapsed 2000))
(check "shared list formatting keeps content" #t (string-contains? list-text "1"))

(define vector-start (%now-ms))
(define vector-text
  (%value->string (list (grow-vector 26 (immutable-vector 1)) (vector 1))))
(define vector-elapsed (- (%now-ms) vector-start))
(check "shared immutable vectors format linearly with a mutable sibling"
       #t
       (< vector-elapsed 2000))
(check "shared vector formatting keeps content"
       #t
       (string-contains? vector-text "1"))
