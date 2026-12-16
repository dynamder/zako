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

(check "repeated empty lists format without a shared marker"
       "(() ())"
       (%value->string (list '() '())))
(check "repeated empty lists stay distinct in safe formatting"
       "((1) #<shared> () ())"
       (let ((shared (list 1)))
         (%value->string (list shared shared '() '()))))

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

(define map-holder (vector #f))
(define cyclic-map (hash 'k map-holder))
(vector-set! map-holder 0 cyclic-map)
(define map-text (%value->string cyclic-map))
(check "a cyclic hash map stringifies without aborting" #t (string? map-text))
(check "a cyclic hash map renders a cycle marker"
       #t
       (string-contains? (string-downcase map-text) "cycle"))
(check "a cyclic hash map stays bounded" #t (< (string-length map-text) 4096))

(define set-holder (vector #f))
(define cyclic-set (hashset set-holder))
(vector-set! set-holder 0 cyclic-set)
(define set-text (%value->string cyclic-set))
(check "a cyclic hash set stringifies without aborting" #t (string? set-text))
(check "a cyclic hash set renders a cycle marker"
       #t
       (string-contains? (string-downcase set-text) "cycle"))
(check "a cyclic hash set stays bounded" #t (< (string-length set-text) 4096))

(define (build-hashes n acc)
  (if (= n 0) acc (build-hashes (- n 1) (hash 'k acc))))
(define deep-hash (%value->string (build-hashes 500 0)))
(check "a deep hash map chain is bounded" #t (< (string-length deep-hash) 4096))
(check "a deep hash map chain is truncated" #t (string-contains? deep-hash "..."))

(define (build-hashsets n acc)
  (if (= n 0) acc (build-hashsets (- n 1) (hashset (list n acc)))))
(define deep-hashset (%value->string (build-hashsets 300 0)))
(check "a deep hash set chain is bounded" #t (< (string-length deep-hashset) 4096))
(check "a deep hash set chain is truncated" #t (string-contains? deep-hashset "..."))

(define (grow-pair n x)
  (if (= n 0) x (grow-pair (- n 1) (cons x x))))
(define pair-text (%value->string (grow-pair 22 (cons 1 2))))
(check "a shared pair DAG stays linear" #t (< (string-length pair-text) 4096))
(check "a shared pair DAG marks reuse" #t (string-contains? pair-text "shared"))

(struct dag-node (a b) #:transparent)
(define (grow-node n x)
  (if (= n 0) x (grow-node (- n 1) (dag-node x x))))
(define node-text (%value->string (grow-node 20 1)))
(check "a shared struct DAG stays linear" #t (< (string-length node-text) 4096))
(check "a shared struct DAG marks reuse" #t (string-contains? node-text "shared"))
