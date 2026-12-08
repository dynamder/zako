;;; util.scm --- generic helpers used by the rest of the core.
;;; Steel 0.8.3 lacks a few SRFI-1/string helpers we rely on, so they live here.

(define (string-prefix? prefix text)
  (and (<= (string-length prefix) (string-length text))
       (string=? prefix (substring text 0 (string-length prefix)))))

(define (string-suffix? suffix text)
  (and (<= (string-length suffix) (string-length text))
       (string=? suffix (substring text (- (string-length text) (string-length suffix))
                                   (string-length text)))))

(define (string-join parts sep)
  (if (null? parts)
      ""
      (let loop ((acc (car parts)) (rest (cdr parts)))
        (if (null? rest)
            acc
            (loop (string-append acc sep (car rest)) (cdr rest))))))

(define (alist-remove key alist)
  (filter (lambda (entry) (not (equal? (car entry) key))) alist))

(define (alist-set key value alist)
  (cons (cons key value) (alist-remove key alist)))

(define (alist-get key alist default)
  (let ((entry (assoc key alist)))
    (if entry (cdr entry) default)))

(define (filter pred items)
  (let loop ((items items) (acc '()))
    (cond ((null? items) (reverse acc))
          ((pred (car items)) (loop (cdr items) (cons (car items) acc)))
          (else (loop (cdr items) acc)))))

(define (any pred items)
  (cond ((null? items) #f)
        ((pred (car items)) #t)
        (else (any pred (cdr items)))))

(define (find-first pred items)
  (cond ((null? items) #f)
        ((pred (car items)) (car items))
        (else (find-first pred (cdr items)))))

(define (vector->list v)
  (let loop ((index (- (vector-length v) 1)) (acc '()))
    (if (< index 0)
        acc
        (loop (- index 1) (cons (vector-ref v index) acc)))))

(define (list-take items count)
  (if (or (<= count 0) (null? items))
      '()
      (cons (car items) (list-take (cdr items) (- count 1)))))

(define (common-prefix-2 a b)
  (let loop ((index 0))
    (if (and (< index (string-length a))
             (< index (string-length b))
             (char=? (string-ref a index) (string-ref b index)))
        (loop (+ index 1))
        (substring a 0 index))))

(define (common-prefix strings)
  (if (null? strings)
      ""
      (let loop ((prefix (car strings)) (rest (cdr strings)))
        (if (null? rest)
            prefix
            (loop (common-prefix-2 prefix (car rest)) (cdr rest))))))

(define (value->string value)
  (%value->string value))

(define (replicate text count)
  (if (<= count 0)
      ""
      (string-append text (replicate text (- count 1)))))

(define (string-whitespace? text)
  (or (string=? text " ")
      (string=? text "\t")
      (string=? text "\n")
      (string=? text "\r")))

(provide
  string-prefix? string-suffix? string-join alist-remove
  alist-set alist-get filter any
  find-first vector->list list-take common-prefix-2
  common-prefix value->string replicate string-whitespace?)
