;;; K5: a missing server is a visible error, not a crash; the command loop keeps
;;; working afterwards. The Rust test sets ZAKO_LSP_COMMAND.

(if (string=? (%getenv "ZAKO_LSP_COMMAND") "")
    #t
    (begin
      (lsp-start)
      (check "visible error" #t (string-prefix? "LSP: error:" (current-message)))
      (insert "ok")
      (check-line "typing after error" 1 "ok")))
