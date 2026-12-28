;;; Imenu reports missing server, missing capability, null symbols and
;;; request errors explicitly instead of falling back or showing an empty list.

(test-start "errors")
(define dir (test-dir "imenu-errors"))
(define file (string-append dir "sample.scm"))
(test-write file "(define x 1)\n(display x)\n")

(define-language
  "imenu-no-server" "scheme" "scheme" '("scm") '() '()
  (list (vector "imenu-no-server" (test-python)
                '("lisp/tests/fixtures/fake-lsp.py") "scheme" #f 3000 "null" "null")))
(set-buffer (visit-file file))
(%set-buffer-language! (current-buffer) "imenu-no-server")
(imenu)
(check-echo "no server message" "Imenu: no language server")
(check "no server keeps buffer" #f (find-buffer "*Imenu*"))

(define previous-source (imenu-symbols-source))
(set-imenu-symbols-source! (lambda (buffer) "not a vector"))
(imenu)
(check-echo "invalid symbol source message" "Imenu: invalid symbol list")
(check "invalid symbol source keeps buffer" #f (find-buffer "*Imenu*"))
(set-imenu-symbols-source! (lambda (buffer) (vector "unknown" 1)))
(imenu)
(check-echo "unknown symbol source tag message" "Imenu: invalid symbol list")
(check "unknown symbol source tag keeps buffer" #f (find-buffer "*Imenu*"))
(set-imenu-symbols-source! previous-source)

(define-language
  "imenu-no-symbols" "scheme" "scheme" '("scm") '() '()
  (list (vector "imenu-no-symbols" (test-python)
                '("lisp/tests/fixtures/fake-lsp.py" "--no-symbols")
                "scheme" #f 3000 "null" "null")))
(define no-symbols-file (string-append dir "no-symbols.scm"))
(test-write no-symbols-file "(define x 1)\n(display x)\n")
(set-buffer (visit-file no-symbols-file))
(%set-buffer-language! (current-buffer) "imenu-no-symbols")
(lsp-start)
(lsp-capabilities)
(imenu)
(check-echo "no capability message"
            "Imenu: server does not support textDocument/documentSymbol")
(check "no capability keeps buffer" #f (find-buffer "*Imenu*"))
(lsp-stop)

(define-language
  "imenu-null" "scheme" "scheme" '("scm") '() '()
  (list (vector "imenu-null" (test-python)
                '("lisp/tests/fixtures/fake-lsp.py" "--null-symbols")
                "scheme" #f 3000 "null" "null")))
(define null-file (string-append dir "null.scm"))
(test-write null-file "(define x 1)\n(display x)\n")
(set-buffer (visit-file null-file))
(%set-buffer-language! (current-buffer) "imenu-null")
(lsp-start)
(imenu)
(check-echo "null symbols message" "Imenu: no symbols")
(check "null keeps buffer" #f (find-buffer "*Imenu*"))
(lsp-stop)

(define-language
  "imenu-error" "scheme" "scheme" '("scm") '() '()
  (list (vector "imenu-error" (test-python)
                '("lisp/tests/fixtures/fake-lsp.py" "--symbols-error")
                "scheme" #f 3000 "null" "null")))
(define error-file (string-append dir "error.scm"))
(test-write error-file "(define x 1)\n(display x)\n")
(set-buffer (visit-file error-file))
(%set-buffer-language! (current-buffer) "imenu-error")
(lsp-start)
(imenu)
(check "request error message prefix" #t
       (string-prefix? "Imenu: textDocument/documentSymbol" (current-message)))
(check "request error carries message" #t
       (string-contains? (current-message) "no symbols here"))
(lsp-stop)

(define-language
  "imenu-timeout" "scheme" "scheme" '("scm") '() '()
  (list (vector "imenu-timeout" (test-python)
                '("lisp/tests/fixtures/fake-lsp.py" "--slow-symbols")
                "scheme" #f 1000 "null" "null")))
(define timeout-file (string-append dir "timeout.scm"))
(test-write timeout-file "(define x 1)\n(display x)\n")
(set-buffer (visit-file timeout-file))
(%set-buffer-language! (current-buffer) "imenu-timeout")
(lsp-start)
(imenu)
(check-echo "timeout message"
            "Imenu: textDocument/documentSymbol timed out")
(lsp-stop)
