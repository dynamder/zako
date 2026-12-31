;;; faces.scm --- default colours for syntax highlighting.
;;;
;;; A face that is never defined simply does not paint, which is how `variable`
;;; stays plain text instead of colouring every symbol.

(%define-face "keyword" "cyan" "" #t #f #f #f)
(%define-face "string" "green" "" #f #f #f #f)
(%define-face "comment" "gray" "" #f #t #f #f)
(%define-face "number" "magenta" "" #f #f #f #f)
(%define-face "constant" "light-magenta" "" #f #f #f #f)
(%define-face "function" "light-blue" "" #f #f #f #f)
(%define-face "operator" "light-yellow" "" #f #f #f #f)
(%define-face "delimiter" "dark-gray" "" #f #f #f #f)
(%define-face "type" "light-cyan" "" #f #f #f #f)
(%define-face "fold" "gray" "#3b4252" #f #t #f #f)
(%define-face "virtual" "light-cyan" "#3b4252" #f #t #f #f)

;; Manual/help buffers use these; generated text only names them.
(%define-face "doc-header" "gray" "" #f #f #f #f)
(%define-face "doc-heading-1" "light-cyan" "" #t #f #f #f)
(%define-face "doc-heading-2" "light-blue" "" #t #f #f #f)
(%define-face "doc-heading-3" "light-blue" "" #f #t #f #f)
(%define-face "doc-code" "green" "" #f #f #f #f)
(%define-face "doc-link" "light-blue" "" #f #f #t #f)
(%define-face "doc-strong" "" "" #t #f #f #f)
(%define-face "doc-em" "" "" #f #t #f #f)
(%define-face "doc-quote" "gray" "" #f #t #f #f)
(%define-face "doc-table-header" "light-cyan" "" #t #f #f #f)
(%define-face "doc-rule" "dark-gray" "" #f #f #f #f)

;; Diagnostics are underlined rather than recoloured: crossterm has no wavy
;; underline, so severity is carried by colour plus a solid underline.
(%define-face "error" "light-red" "" #f #f #t #f)
(%define-face "warning" "light-yellow" "" #f #f #t #f)
(%define-face "info" "light-blue" "" #f #f #t #f)

;; Search highlights carry the signal in the background so the underlying
;; syntax colour still reads through. The lazy face uses gray rather than a
;; dimmer yellow: several terminal themes collapse yellow/light-yellow.
(%define-face "isearch" "black" "light-yellow" #f #f #f #f)
(%define-face "isearch-lazy" "black" "gray" #f #f #f #f)
(%define-face "isearch-fail" "black" "light-red" #f #f #f #f)

;; Dish listing faces.
(%define-face "dish-header" "gray" "" #t #f #f #f)
(%define-face "dish-marked" "light-yellow" "" #t #f #f #f)
(%define-face "dish-directory" "light-blue" "" #t #f #f #f)

;; Severity → face policy. Rust renders diagnostics through this table instead
;; of hard-coding names, so a theme only has to change this file.
(%set-diagnostic-face! 1 (%face-id "error"))
(%set-diagnostic-face! 2 (%face-id "warning"))
(%set-diagnostic-face! 3 (%face-id "info"))
