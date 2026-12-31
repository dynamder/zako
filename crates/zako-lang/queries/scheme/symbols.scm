((list
   .
   (symbol) @keyword
   .
   (symbol) @name)
 @symbol
 (#match? @keyword "^(define|define-values|define-syntax|define-record-type|define-struct)$"))

((list
   .
   (symbol) @keyword
   .
   (list
     .
     (symbol) @name))
 @symbol
 (#match? @keyword "^(define|define-values|define-syntax|define-record-type|define-struct)$"))
