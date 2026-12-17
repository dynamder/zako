;;; lsp-auto-start-setting --- the Scheme-level auto-start box.

(test-start "lsp-auto-start-setting")

(check "harness disabled auto start" #f (unbox *lsp-auto-start*))
(set-box! *lsp-auto-start* #t)
(check "auto start can be enabled" #t (unbox *lsp-auto-start*))
(run-hooks 'after-init-hook)
(set-box! *lsp-auto-start* #f)
(run-hooks 'after-init-hook)
(check "auto start stays disabled" #f (unbox *lsp-auto-start*))
