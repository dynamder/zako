;;; lsp-auto-start-setting --- the Scheme-level auto-start switch.

(test-start "lsp-auto-start-setting")

(set-lsp-auto-start! #f)
(check "auto start disabled" #f (lsp-auto-start?))
(check "setter normalizes true" #t (set-lsp-auto-start! 1))
(check "auto start enabled" #t (lsp-auto-start?))
(check "setter normalizes false" #f (set-lsp-auto-start! #f))
(check "auto start disabled again" #f (lsp-auto-start?))
