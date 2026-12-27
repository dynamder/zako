;;; LSP completion dedupes by label, displays kind/detail and selects by index.

(test-start "lsp-completion")
(set-buffer (find-buffer "*scratch*"))

(check "lsp-completion default binding" 'lsp-completion
       (lookup-key-exact (key-sequence-string (kbd "C-c C-j"))))

(define rows
  (list
   (vector "dup" "function" "first" "doc1" "one" 0 1)
   (vector "dup" "variable" "second" "doc2" "two" 0 1)
   (vector "other" "method" "third" "doc3" "three" 0 1)))
(define items (lsp-completion-items rows))

(check "duplicate labels deduped" 2 (length items))
(check "dedupe keeps first row label" "dup"
       (completion-item-label (car items)))
(check "row index is candidate value" 0 (completion-item-value (car items)))
(check "kind and detail displayed" "dup  function  first"
       (completion-item-display (car items)))
(check "select second row by index"
       "two"
       (vector-ref (lsp-completion-select rows 1) 4))
(check "select by label"
       "one"
       (vector-ref (lsp-completion-select rows "dup") 4))
(check "empty selection" #f (lsp-completion-select rows ""))
(check "out of range selection" #f (lsp-completion-select rows 99))

(define state (make-completion-state
               "Completion: " (completion-static-provider items) "" #t))
(define filtered (completion-state-replace-input state "ot" -1 "ot"))
(check "lsp candidates filter by label" 1
       (length (completion-state-items filtered)))
(check "filtered lsp candidate keeps row index" 2
       (completion-item-value (car (completion-state-items filtered))))
(check "accepted lsp value is row index" 2
       (completion-accept-value (completion-state-cycle filtered 1)))

(define duplicate-items
  (list (completion-item 0 "same" "function" "first")
        (completion-item 1 "same" "variable" "second")))
(define duplicate-state
  (make-completion-state
   "Dup: " (completion-static-provider duplicate-items) "" #t))
(define duplicate-selected
  (completion-state-cycle (completion-state-cycle duplicate-state 1) 1))
(check "duplicate labels cycle by position" 1
       (completion-state-selected duplicate-selected))
(check "duplicate labels accept second index" 1
       (completion-accept-value duplicate-selected))
